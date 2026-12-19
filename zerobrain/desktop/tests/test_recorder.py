import json
import os
import sys
import threading
import time
import wave
from datetime import datetime, timedelta, timezone

import numpy as np
import pytest

import recorder as rc
import zbaudio as za


def wav_info(path):
    with wave.open(path, "rb") as w:
        return w.getnchannels(), w.getframerate(), w.getnframes(), w.readframes(w.getnframes())


class FakeStream:
    """Gives stereo blocks in real time (sleeps for the block length), like a sound card."""

    def __init__(self, samplerate, amp=0.3, freq=440.0, channels=2, realtime=True):
        self.samplerate = samplerate
        self.amp, self.freq, self.channels, self.realtime = amp, freq, channels, realtime
        self.pos = 0
        self.closed = False

    def read(self, frames):
        if self.realtime:
            time.sleep(frames / self.samplerate)
        t = (self.pos + np.arange(frames)) / self.samplerate
        self.pos += frames
        mono = (self.amp * np.sin(2 * np.pi * self.freq * t)).astype(np.float32)
        return np.repeat(mono[:, None], self.channels, axis=1)

    def close(self):
        self.closed = True


class StalledStream(FakeStream):
    """WASAPI loopback while nothing plays: read() never returns until released."""
    release = threading.Event()

    def read(self, frames):
        self.release.wait()
        raise RuntimeError("released")


class FakeBackend:
    def __init__(self, loopback="ok"):
        self.loopback = loopback
        self.streams = []

    def open_mic(self, samplerate):
        s = FakeStream(samplerate)
        self.streams.append(s)
        return s

    def open_loopback(self, samplerate):
        if self.loopback == "fail":
            raise RuntimeError("no loopback device")
        s = StalledStream(samplerate) if self.loopback == "stall" else FakeStream(samplerate, freq=880)
        self.streams.append(s)
        return s

    def describe(self):
        return "Microphones:\n  Fake mic"


FIXED_NOW = datetime(2026, 12, 19, 10, 0, 0, tzinfo=timezone(timedelta(hours=6)))


def make_rec(tmp_path, backend, **kw):
    times = iter([FIXED_NOW, FIXED_NOW + timedelta(seconds=1)])
    return rc.Recorder(backend, str(tmp_path), "Call with REHAB", chunk_seconds=0.1,
                       now=lambda: next(times), out=lambda s: None, **kw)


# ---- Track logic with a fake clock

def make_track(tmp_path):
    w = za.ChunkedWavWriter(str(tmp_path / "t.wav"))
    t = rc.Track("them", None, w, 48000, 1.0, clock=lambda: 0.0)
    t.start_time = 0.0
    return t


def block(seconds, rate=48000):
    return np.full((int(seconds * rate), 2), 0.1, dtype=np.float32)


def test_track_fills_gap_when_stream_stalls(tmp_path):
    t = make_track(tmp_path)
    t.handle_block(block(1.0), now=1.0)
    assert t.padded_frames == 0
    t.handle_block(block(1.0), now=7.0)  # nothing came for 5 s (laptop silent)
    assert t.padded_frames == pytest.approx(80000, abs=2)
    assert t.writer.frames == pytest.approx(7 * 16000, abs=2)
    t.writer.close()


def test_track_ignores_small_jitter(tmp_path):
    t = make_track(tmp_path)
    for i, now in enumerate([1.0, 2.5, 3.2, 4.4]):  # within the 1 s tolerance
        t.handle_block(block(1.0), now=now)
    assert t.padded_frames == 0
    t.writer.close()


def test_track_level_and_staleness(tmp_path):
    t = make_track(tmp_path)
    assert t.display_level(0.0) is None
    t.handle_block(block(0.5), now=0.5)
    assert t.display_level(1.0) == pytest.approx(-20.0, abs=0.1)
    assert t.display_level(3.0) is None  # no data for 2.5 s
    t.writer.close()


# ---- whole recordings with fake devices (real threads, real time)

def test_recording_two_tracks(tmp_path):
    be = FakeBackend()
    rec = make_rec(tmp_path, be)
    paths = rec.start()
    time.sleep(0.7)
    assert "REC 00:00:00" in rec.meter_line() and "me [" in rec.meter_line() and "them [" in rec.meter_line()
    meta = rec.stop()
    stamp = "20261219-100000"
    assert paths == za.track_paths(str(tmp_path), stamp)
    for name in ("me", "them"):
        ch, rate, n, _ = wav_info(paths[name])
        assert (ch, rate) == (1, 16000)
        assert 0.4 * 16000 < n < 1.2 * 16000
    data = json.load(open(paths["json"], encoding="utf-8"))
    assert data == meta
    assert data["title"] == "Call with REHAB"
    assert data["start"] == "2026-12-19T10:00:00+06:00" and data["end"] == "2026-12-19T10:00:01+06:00"
    assert data["tracks"] == {"me": f"{stamp}-me.wav", "them": f"{stamp}-them.wav"}
    assert data["stopped_by"] == "user" and "errors" not in data
    assert all(s.closed for s in be.streams)


def test_sidecar_written_at_start_with_no_end(tmp_path):
    rec = make_rec(tmp_path, FakeBackend())
    paths = rec.start()
    try:
        assert json.load(open(paths["json"]))["end"] is None
    finally:
        rec.stop()


def test_mic_only(tmp_path):
    rec = make_rec(tmp_path, FakeBackend(), mic_only=True)
    paths = rec.start()
    time.sleep(0.3)
    meta = rec.stop()
    assert os.path.exists(paths["me"]) and not os.path.exists(paths["them"])
    assert list(meta["tracks"]) == ["me"]


def test_stalled_loopback_is_padded_to_the_end(tmp_path):
    StalledStream.release.clear()
    rec = make_rec(tmp_path, FakeBackend(loopback="stall"))
    paths = rec.start()
    time.sleep(1.4)
    assert "them [" in rec.meter_line() and "no data" in rec.meter_line()
    rec.stop()
    StalledStream.release.set()
    me_n = wav_info(paths["me"])[2]
    them_n = wav_info(paths["them"])[2]
    assert them_n >= me_n - 16000  # both files cover the same time
    assert not np.frombuffer(wav_info(paths["them"])[3], dtype="<i2").any()


def test_failed_loopback_keeps_mic_and_reports(tmp_path):
    rec = make_rec(tmp_path, FakeBackend(loopback="fail"))
    paths = rec.start()
    time.sleep(0.4)
    assert "ERROR them: no loopback device" in rec.meter_line()
    assert rec.should_stop() is None  # mic still works
    meta = rec.stop()
    assert meta["errors"] == {"them": "no loopback device"}
    assert wav_info(paths["me"])[2] > 0


def test_should_stop_on_max_minutes(tmp_path):
    clock = [0.0]
    rec = rc.Recorder(FakeBackend(), str(tmp_path), "t", max_minutes=1, clock=lambda: clock[0])
    rec._t0 = 0.0
    clock[0] = 59.9
    assert rec.should_stop() is None
    clock[0] = 60.0
    assert rec.should_stop() == "max-minutes"


def test_run_stops_on_ctrl_c(tmp_path, capsys):
    rec = make_rec(tmp_path, FakeBackend())
    calls = []

    def fake_sleep(s):
        calls.append(s)
        time.sleep(0.1)
        if len(calls) >= 4:
            raise KeyboardInterrupt
    meta = rec.run(sleep=fake_sleep)
    assert meta["stopped_by"] == "user"
    assert "REC 00:00:00" in capsys.readouterr().out


def test_run_stops_at_max_minutes(tmp_path):
    rec = make_rec(tmp_path, FakeBackend(), max_minutes=0.4 / 60)
    meta = rec.run(tick_s=0.05)
    assert meta["stopped_by"] == "max-minutes"


# ---- settings and command line

def test_default_dir():
    assert rc.default_recordings_dir({"USERPROFILE": "C:\\Users\\a"}) == os.path.join(
        "C:\\Users\\a", "ZeroBrain", "recordings")
    assert rc.default_recordings_dir({"ZB_RECORDINGS_DIR": "/x", "USERPROFILE": "u"}) == "/x"


def test_parse_args(monkeypatch):
    monkeypatch.setenv("ZB_RECORDINGS_DIR", "/rec")
    a = rc.parse_args(["start", "Weekly sync", "--max-minutes", "0"])
    assert (a.title, a.max_minutes, a.dir, a.mic_only) == ("Weekly sync", None, "/rec", False)
    a = rc.parse_args(["start"])
    assert a.title == "Meeting" and a.max_minutes == 180
    with pytest.raises(SystemExit):
        rc.parse_args(["start", "--chunk-seconds", "60"])
    with pytest.raises(SystemExit):
        rc.parse_args([])


def test_main_devices_and_missing_package(capsys):
    assert rc.main(["devices"], backend_factory=FakeBackend) == 0
    assert "Fake mic" in capsys.readouterr().out

    def missing():
        raise ImportError("soundcard")
    assert rc.main(["devices"], backend_factory=missing) == 2
    assert "requirements-recorder.txt" in capsys.readouterr().out


def test_main_start_end_to_end(tmp_path, capsys, monkeypatch):
    monkeypatch.setattr(rc.Recorder, "run", lambda self: (self.start(), time.sleep(0.3), self.stop())[2])
    code = rc.main(["start", "Demo", "--dir", str(tmp_path)], backend_factory=FakeBackend)
    out = capsys.readouterr().out
    assert code == 0
    assert "tell everyone you are recording" in out and "Stopped (user)" in out
    assert len(list(tmp_path.glob("*-me.wav"))) == 1 and len(list(tmp_path.glob("*.json"))) == 1


def test_no_device_libraries_imported():
    for mod in ("soundcard", "pynput", "keyboard", "pyperclip", "faster_whisper", "moonshine_onnx"):
        assert mod not in sys.modules
