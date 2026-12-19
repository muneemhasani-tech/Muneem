import os
import threading
import wave
from datetime import datetime, timedelta, timezone

import numpy as np
import pytest

import zbaudio as za


def sine(freq, seconds, rate, amp=0.5):
    t = np.arange(int(seconds * rate)) / rate
    return (amp * np.sin(2 * np.pi * freq * t)).astype(np.float32)


def peak_freq(x, rate):
    spec = np.abs(np.fft.rfft(x * np.hanning(len(x))))
    return np.argmax(spec) * rate / len(x)


# ---- downmix and samples

def test_to_mono_averages_channels():
    st = np.array([[1.0, 0.0], [0.5, 0.5], [-1.0, 1.0]], dtype=np.float32)
    assert np.allclose(za.to_mono(st), [0.5, 0.5, 0.0])


def test_to_mono_passthrough_and_single_column():
    x = np.array([0.1, 0.2], dtype=np.float32)
    assert np.array_equal(za.to_mono(x), x)
    assert np.array_equal(za.to_mono(x[:, None]), x)


def test_to_mono_rejects_3d():
    with pytest.raises(ValueError):
        za.to_mono(np.zeros((2, 2, 2)))


def test_pcm16_round_trip_and_clip():
    b = za.float_to_pcm16(np.array([0.0, 1.0, -1.0, 2.0, -3.0, 0.5]))
    v = np.frombuffer(b, dtype="<i2")
    assert list(v) == [0, 32767, -32767, 32767, -32767, 16384]
    assert np.allclose(za.pcm16_to_float(b)[:3], [0, 1, -1], atol=1e-4)


# ---- resampling

@pytest.mark.parametrize("src", [48000, 44100, 32000])
def test_resample_length(src):
    out = za.resample(np.zeros(src * 2, dtype=np.float32), src, 16000)
    assert abs(len(out) - 32000) <= 1


def test_resample_chunked_equals_whole():
    rng = np.random.default_rng(1)
    x = (rng.standard_normal(48000 * 2) * 0.1).astype(np.float32)
    whole = za.StreamResampler(48000).process(x)
    r = za.StreamResampler(48000)
    pieces, i = [], 0
    for size in [1, 7, 480, 999, 4800, 13, 48000]:
        pieces.append(r.process(x[i:i + size]))
        i += size
    pieces.append(r.process(x[i:]))
    chunked = np.concatenate(pieces)
    assert len(chunked) == len(whole)
    assert np.allclose(chunked, whole, atol=1e-5)


def test_resample_chunked_44100_count():
    r = za.StreamResampler(44100)
    total = sum(len(r.process(np.zeros(441, dtype=np.float32))) for _ in range(1000))  # 10 s
    assert abs(total - 160000) <= 1


def test_resample_keeps_speech_band_frequency():
    out = za.resample(sine(440, 1.0, 48000), 48000)
    assert abs(peak_freq(out, 16000) - 440) < 3
    assert abs(za.rms_db(out) - za.rms_db(sine(440, 1.0, 48000))) < 0.5


def test_resample_removes_alias_above_nyquist():
    out = za.resample(sine(12000, 1.0, 48000), 48000)  # would alias to 4 kHz
    assert za.rms_db(out[200:]) < za.rms_db(sine(12000, 1.0, 48000)) - 30


def test_resample_upsample_and_same_rate():
    assert abs(len(za.resample(np.zeros(8000), 8000, 16000)) - 16000) <= 2
    x = np.arange(5, dtype=np.float32)
    assert np.array_equal(za.resample(x, 16000, 16000), x)


def test_resampler_rejects_stereo_and_bad_rate():
    with pytest.raises(ValueError):
        za.StreamResampler(48000).process(np.zeros((10, 2)))
    with pytest.raises(ValueError):
        za.StreamResampler(0)


# ---- level meter

def test_rms_db_values():
    assert abs(za.rms_db(sine(1000, 1, 16000, amp=1.0)) - (-3.01)) < 0.05
    assert za.rms_db(np.zeros(100)) == -120.0
    assert za.rms_db(np.zeros(0)) == -120.0


def test_meter_bar():
    assert za.meter_bar(0, 10) == "#" * 10
    assert za.meter_bar(-60, 10) == "." * 10
    assert za.meter_bar(-100, 10) == "." * 10
    assert za.meter_bar(-30, 10) == "#####....."
    assert za.meter_bar(5, 10) == "#" * 10


def test_format_meter_shows_both_tracks():
    line = za.format_meter({"me": -20.0, "them": -70.0, "x": None}, 3725, width=10)
    assert line.startswith("REC 01:02:05")
    assert "me [#######...]   -20 dB" in line
    assert "them [..........] no sound" in line
    assert "x [..........] no data" in line


# ---- silence trimming

def test_trim_all_silence_is_empty():
    assert za.trim_silence(np.zeros(16000)).size == 0
    assert za.trim_silence(np.zeros(0)).size == 0


def test_trim_leading_and_trailing_keeps_pad():
    speech = sine(300, 1.0, 16000, amp=0.3)
    x = np.concatenate([np.zeros(32000), speech, np.zeros(32000)]).astype(np.float32)
    out = za.trim_silence(x, pad_ms=200)
    assert 1.3 <= len(out) / 16000 <= 1.5  # 1 s speech + about 0.2 s each side
    assert za.rms_db(out) > -20


def test_trim_shortens_long_inner_pause_only():
    s = sine(300, 0.5, 16000, amp=0.3)
    long_gap = np.concatenate([s, np.zeros(16000 * 3), s])
    out = za.trim_silence(long_gap, pad_ms=0, max_gap_ms=600)
    assert abs(len(out) / 16000 - (1.0 + 0.6)) < 0.07
    short_gap = np.concatenate([s, np.zeros(int(16000 * 0.3)), s])
    out2 = za.trim_silence(short_gap, pad_ms=0, max_gap_ms=600)
    assert abs(len(out2) - len(short_gap)) <= 480


def test_trim_no_gap_limit_keeps_inner_pause():
    s = sine(300, 0.5, 16000, amp=0.3)
    x = np.concatenate([np.zeros(16000), s, np.zeros(16000 * 2), s, np.zeros(16000)])
    out = za.trim_silence(x, pad_ms=0, max_gap_ms=None)
    assert abs(len(out) / 16000 - 3.0) < 0.07  # outer silence gone, inner 2 s kept


def test_trim_threshold():
    quiet = sine(300, 1.0, 16000, amp=0.003)  # about -53 dB
    assert za.trim_silence(quiet, threshold_db=-40).size == 0
    assert za.trim_silence(quiet, threshold_db=-60).size > 0


# ---- WAV writing

def read_wav(path):
    with wave.open(path, "rb") as w:
        return w.getnchannels(), w.getframerate(), w.getsampwidth(), w.getnframes(), w.readframes(w.getnframes())


def test_wav_bytes_valid(tmp_path):
    p = tmp_path / "a.wav"
    p.write_bytes(za.wav_bytes(np.zeros(1600)))
    assert read_wav(str(p))[:4] == (1, 16000, 2, 1600)


def test_chunked_writer_is_valid_after_every_chunk(tmp_path):
    p = str(tmp_path / "t.wav")
    w = za.ChunkedWavWriter(p)
    for i in range(3):
        w.write(np.full(1600, 0.25, dtype=np.float32))
        ch, rate, width, n, _ = read_wav(p)  # readable while still open
        assert (ch, rate, width, n) == (1, 16000, 2, 1600 * (i + 1))
    w.close()
    assert read_wav(p)[3] == 4800
    assert w.seconds == pytest.approx(0.3)


def test_chunked_writer_survives_crash_mid_chunk(tmp_path):
    p = str(tmp_path / "crash.wav")
    w = za.ChunkedWavWriter(p)
    w.write(np.full(16000, 0.1, dtype=np.float32))
    # simulate the process dying while the next chunk was half written
    with open(p, "ab") as f:
        f.write(b"\x01\x02" * 333 + b"\x03")
    n = read_wav(p)[3]
    assert n == 16000  # everything up to the last whole chunk is there


def test_chunked_writer_pad_and_close(tmp_path):
    p = str(tmp_path / "p.wav")
    w = za.ChunkedWavWriter(p)
    w.write(np.ones(100, dtype=np.float32) * 0.5)
    assert w.pad_to(1000) == 900
    assert w.pad_to(500) == 0
    w.close()
    w.write(np.ones(100))  # ignored after close
    w.close()  # twice is fine
    _, _, _, n, data = read_wav(p)
    assert n == 1000
    v = np.frombuffer(data, dtype="<i2")
    assert v[:100].min() > 16000 and not v[100:].any()


def test_chunked_writer_threads(tmp_path):
    p = str(tmp_path / "th.wav")
    w = za.ChunkedWavWriter(p, fsync_every=50)

    def work():
        for _ in range(50):
            w.write(np.zeros(160, dtype=np.float32))
    ts = [threading.Thread(target=work) for _ in range(4)]
    [t.start() for t in ts]
    [t.join() for t in ts]
    w.close()
    assert read_wav(p)[3] == 4 * 50 * 160


# ---- names and sidecar

def test_make_stamp_and_collision(tmp_path):
    now = datetime(2026, 12, 19, 15, 30, 12)
    assert za.make_stamp(now, str(tmp_path)) == "20261219-153012"
    (tmp_path / "20261219-153012-me.wav").write_bytes(b"")
    assert za.make_stamp(now, str(tmp_path)) == "20261219-153012-2"
    (tmp_path / "20261219-153012-2.json").write_text("{}")
    assert za.make_stamp(now, str(tmp_path)) == "20261219-153012-3"


def test_track_paths():
    p = za.track_paths("/r", "20261219-153012")
    assert p["me"].endswith("20261219-153012-me.wav")
    assert p["them"].endswith("20261219-153012-them.wav")
    assert p["json"].endswith("20261219-153012.json")


def test_sidecar_open_and_closed(tmp_path):
    tz = timezone(timedelta(hours=6))
    start = datetime(2026, 12, 19, 10, 0, 0, tzinfo=tz)
    tracks = {"me": "/x/s-me.wav", "them": "/x/s-them.wav"}
    open_ = za.sidecar("Call with ড", start, None, tracks)
    assert open_ == {"title": "Call with ড", "start": "2026-12-19T10:00:00+06:00", "end": None,
                     "sample_rate": 16000, "tracks": {"me": "s-me.wav", "them": "s-them.wav"}}
    closed = za.sidecar("t", start, start + timedelta(minutes=5, seconds=3), tracks, stopped_by="user")
    assert closed["end"] == "2026-12-19T10:05:03+06:00"
    assert closed["duration_seconds"] == 303.0 and closed["stopped_by"] == "user"
    path = str(tmp_path / "s.json")
    za.write_sidecar(path, open_)
    import json
    assert json.load(open(path, encoding="utf-8"))["title"] == "Call with ড"
    assert not os.path.exists(path + ".tmp")
