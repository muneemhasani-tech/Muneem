"""ZeroBrain meeting recorder (Windows). Replaces Granola's capture step.

Records the default microphone ("me") and what the laptop plays ("them", WASAPI loopback)
as two 16 kHz mono WAV files, plus a JSON sidecar, into the recordings folder. The ZeroBrain
daemon in WSL picks them up from MEETINGS_DIR, transcribes and summarises them.

    python recorder.py start "Call with REHAB"        # Ctrl+C to stop
    python recorder.py start "Site visit" --mic-only --max-minutes 90
    python recorder.py devices                         # list microphones and speakers

Tell everyone on the call that you are recording before you start.
"""
from __future__ import annotations

import argparse
import os
import sys
import threading
import time
import warnings
from datetime import datetime
from typing import Callable, Dict, Optional, Protocol

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import zbaudio as za  # noqa: E402

DEFAULT_CAPTURE_RATE = 48000
CONSENT_LINE = ("Quick note: I'm recording this call so I can take accurate notes. "
                "The recording stays on my own laptop. Tell me if you'd rather I didn't.")


def default_recordings_dir(env: Optional[dict] = None) -> str:
    env = os.environ if env is None else env
    if env.get("ZB_RECORDINGS_DIR"):
        return env["ZB_RECORDINGS_DIR"]
    home = env.get("USERPROFILE") or os.path.expanduser("~")
    return os.path.join(home, "ZeroBrain", "recordings")


# ---------------------------------------------------------------- device interface

class AudioStream(Protocol):
    """An open capture stream. read() blocks and returns (frames, channels) float32."""
    samplerate: int

    def read(self, frames: int) -> np.ndarray: ...
    def close(self) -> None: ...


class AudioBackend(Protocol):
    def open_mic(self, samplerate: int) -> AudioStream: ...
    def open_loopback(self, samplerate: int) -> AudioStream: ...
    def describe(self) -> str: ...


class SoundcardStream:
    def __init__(self, device, samplerate: int):
        self.samplerate = samplerate
        self._ctx = device.recorder(samplerate=samplerate)
        self._rec = self._ctx.__enter__()

    def read(self, frames: int) -> np.ndarray:
        return self._rec.record(numframes=frames)

    def close(self) -> None:
        try:
            self._ctx.__exit__(None, None, None)
        except Exception:
            pass


class SoundcardBackend:
    """Real devices through the `soundcard` library (WASAPI on Windows). Imported lazily."""

    def __init__(self):
        import soundcard  # noqa: WPS433  (lazy: not needed for tests)
        warnings.filterwarnings("ignore", message=".*data discontinuity.*")
        self.sc = soundcard

    def open_mic(self, samplerate: int) -> AudioStream:
        _com_init()
        return SoundcardStream(self.sc.default_microphone(), samplerate)

    def open_loopback(self, samplerate: int) -> AudioStream:
        _com_init()
        speaker = self.sc.default_speaker()
        loop = self.sc.get_microphone(id=str(speaker.name), include_loopback=True)
        return SoundcardStream(loop, samplerate)

    def describe(self) -> str:
        lines = ["Microphones:"]
        lines += [f"  {m.name}" for m in self.sc.all_microphones()]
        lines.append(f"  default: {self.sc.default_microphone().name}")
        lines.append("Speakers (loopback records the default one):")
        lines += [f"  {s.name}" for s in self.sc.all_speakers()]
        lines.append(f"  default: {self.sc.default_speaker().name}")
        return "\n".join(lines)


def _com_init() -> None:
    """soundcard uses COM on Windows; each thread that opens a device needs it initialised."""
    if sys.platform == "win32":
        try:
            import ctypes
            ctypes.windll.ole32.CoInitializeEx(None, 0)  # COINIT_MULTITHREADED; S_FALSE if done
        except Exception:
            pass


# ---------------------------------------------------------------- one track

class Track:
    """Reads one stream in a thread, downmixes, resamples to 16 kHz and writes chunks.

    If the stream stalls (WASAPI loopback sends nothing while the laptop plays nothing),
    silence is added for the gap so both files stay aligned to the wall clock.
    """

    def __init__(self, name: str, open_stream: Callable[[], AudioStream], writer: za.ChunkedWavWriter,
                 capture_rate: int, chunk_seconds: float, clock: Callable[[], float],
                 gap_tolerance_s: float = 1.0):
        self.name = name
        self.open_stream = open_stream
        self.writer = writer
        self.capture_rate = capture_rate
        self.chunk_frames = max(1, int(capture_rate * chunk_seconds))
        self.clock = clock
        self.gap_tolerance_s = gap_tolerance_s
        self.resampler = za.StreamResampler(capture_rate, za.TARGET_RATE)
        self.level_db: Optional[float] = None
        self.last_data_at: Optional[float] = None
        self.error: Optional[BaseException] = None
        self.padded_frames = 0
        self.start_time: Optional[float] = None
        self._stop = threading.Event()
        self._thread: Optional[threading.Thread] = None

    def start(self, start_time: float) -> None:
        self.start_time = start_time
        self._thread = threading.Thread(target=self._run, name=f"track-{self.name}", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()

    def join(self, timeout: float) -> None:
        if self._thread:
            self._thread.join(timeout)

    def _run(self) -> None:
        stream = None
        try:
            stream = self.open_stream()
            while not self._stop.is_set():
                block = stream.read(self.chunk_frames)
                if self._stop.is_set():
                    break
                self.handle_block(block, self.clock())
        except BaseException as e:  # shown on the meter line and at the end
            self.error = e
        finally:
            if stream is not None:
                stream.close()

    def handle_block(self, block: np.ndarray, now: float) -> None:
        mono = za.to_mono(block)
        out = self.resampler.process(mono)
        expected_before = (now - self.start_time) * za.TARGET_RATE - len(out)
        if self.writer.frames < expected_before - self.gap_tolerance_s * za.TARGET_RATE:
            self.padded_frames += self.writer.pad_to(int(expected_before))
        self.writer.write(out)
        self.level_db = za.rms_db(mono)
        self.last_data_at = now

    def display_level(self, now: float, stale_after_s: float = 1.5) -> Optional[float]:
        if self.last_data_at is None or now - self.last_data_at > stale_after_s:
            return None
        return self.level_db


# ---------------------------------------------------------------- a recording session

class Recorder:
    def __init__(self, backend: AudioBackend, folder: str, title: str, *, mic_only: bool = False,
                 capture_rate: int = DEFAULT_CAPTURE_RATE, chunk_seconds: float = 1.0,
                 max_minutes: Optional[float] = None, clock: Callable[[], float] = time.monotonic,
                 now: Callable[[], datetime] = lambda: datetime.now().astimezone(),
                 out: Callable[[str], None] = None):
        self.backend = backend
        self.folder = folder
        self.title = title
        self.mic_only = mic_only
        self.capture_rate = capture_rate
        self.chunk_seconds = chunk_seconds
        self.max_minutes = max_minutes
        self.clock = clock
        self.now = now
        self.out = out or (lambda s: print(s, flush=True))
        self.tracks: Dict[str, Track] = {}
        self.paths: dict = {}
        self.started_at: Optional[datetime] = None
        self._t0 = 0.0

    def start(self) -> dict:
        os.makedirs(self.folder, exist_ok=True)
        self.started_at = self.now()
        stamp = za.make_stamp(self.started_at, self.folder)
        self.paths = za.track_paths(self.folder, stamp)
        track_files = {"me": self.paths["me"]}
        if not self.mic_only:
            track_files["them"] = self.paths["them"]
        za.write_sidecar(self.paths["json"], za.sidecar(self.title, self.started_at, None, track_files))
        self._t0 = self.clock()
        openers = {"me": lambda: self.backend.open_mic(self.capture_rate)}
        if not self.mic_only:
            openers["them"] = lambda: self.backend.open_loopback(self.capture_rate)
        for name, opener in openers.items():
            w = za.ChunkedWavWriter(track_files[name])
            t = Track(name, opener, w, self.capture_rate, self.chunk_seconds, self.clock)
            self.tracks[name] = t
        for t in self.tracks.values():
            t.start(self._t0)
        return self.paths

    def elapsed(self) -> float:
        return self.clock() - self._t0

    def meter_line(self) -> str:
        now = self.clock()
        levels = {n: t.display_level(now) for n, t in self.tracks.items()}
        line = za.format_meter(levels, now - self._t0)
        errs = [f"{n}: {t.error}" for n, t in self.tracks.items() if t.error]
        if errs:
            line += "  ERROR " + "; ".join(errs)
        return line

    def should_stop(self) -> Optional[str]:
        if self.max_minutes is not None and self.elapsed() >= self.max_minutes * 60:
            return "max-minutes"
        if self.tracks and all(t.error is not None for t in self.tracks.values()):
            return "error"
        return None

    def stop(self, reason: str = "user") -> dict:
        for t in self.tracks.values():
            t.stop()
        for t in self.tracks.values():
            t.join(timeout=self.chunk_seconds + 1.0)
        end_frames = int(self.elapsed() * za.TARGET_RATE)
        for t in self.tracks.values():
            # loopback may have been silent (no data) at the end: pad so both files end together
            if t.writer.frames < end_frames - t.gap_tolerance_s * za.TARGET_RATE:
                t.padded_frames += t.writer.pad_to(end_frames)
            t.writer.close()
        end = self.now()
        files = {n: t.writer.path for n, t in self.tracks.items()}
        meta = za.sidecar(self.title, self.started_at, end, files, stopped_by=reason)
        errors = {n: str(t.error) for n, t in self.tracks.items() if t.error}
        if errors:
            meta["errors"] = errors
        za.write_sidecar(self.paths["json"], meta)
        return meta

    def run(self, tick_s: float = 0.25, sleep: Callable[[float], None] = time.sleep) -> dict:
        """Start, show the meter until Ctrl+C or a limit, then stop. Returns the sidecar."""
        self.start()
        reason = "user"
        try:
            while True:
                r = self.should_stop()
                if r:
                    reason = r
                    break
                sys.stdout.write("\r" + self.meter_line() + "   ")
                sys.stdout.flush()
                sleep(tick_s)
        except KeyboardInterrupt:
            reason = "user"
        sys.stdout.write("\n")
        return self.stop(reason)


# ---------------------------------------------------------------- command line

def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="ZeroBrain meeting recorder (mic + system audio)")
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("start", help="start recording; Ctrl+C to stop")
    s.add_argument("title", nargs="?", default="Meeting")
    s.add_argument("--dir", default=None, help="recordings folder (default %%USERPROFILE%%\\ZeroBrain\\recordings)")
    s.add_argument("--max-minutes", type=float, default=180.0, help="hard stop (default 180; 0 = none)")
    s.add_argument("--mic-only", action="store_true", help="in-person meeting: no system audio track")
    s.add_argument("--capture-rate", type=int, default=DEFAULT_CAPTURE_RATE)
    s.add_argument("--chunk-seconds", type=float, default=1.0,
                   help="how often audio is saved to disk (a crash loses at most this much)")
    sub.add_parser("devices", help="list microphones and speakers")
    return p


def parse_args(argv) -> argparse.Namespace:
    a = build_parser().parse_args(argv)
    if a.cmd == "start":
        if a.max_minutes is not None and a.max_minutes <= 0:
            a.max_minutes = None
        if not (0.1 <= a.chunk_seconds <= 10):
            raise SystemExit("--chunk-seconds must be between 0.1 and 10")
        if a.capture_rate < 8000:
            raise SystemExit("--capture-rate must be at least 8000")
        a.dir = a.dir or default_recordings_dir()
    return a


def main(argv=None, backend_factory: Callable[[], AudioBackend] = SoundcardBackend) -> int:
    a = parse_args(sys.argv[1:] if argv is None else argv)
    try:
        backend = backend_factory()
    except ImportError:
        print("The 'soundcard' package is missing: pip install -r requirements-recorder.txt")
        return 2
    if a.cmd == "devices":
        print(backend.describe())
        return 0
    print("Reminder: tell everyone you are recording. You can paste this in the call chat:")
    print("  " + CONSENT_LINE)
    print(f"Saving to {a.dir}   (Ctrl+C to stop"
          + (f", stops by itself after {a.max_minutes:g} min)" if a.max_minutes else ")"))
    rec = Recorder(backend, a.dir, a.title, mic_only=a.mic_only, capture_rate=a.capture_rate,
                   chunk_seconds=a.chunk_seconds, max_minutes=a.max_minutes)
    meta = rec.run()
    print(f"Stopped ({meta['stopped_by']}) after {meta.get('duration_seconds', 0):.0f} s.")
    for name, f in meta["tracks"].items():
        print(f"  {name}: {os.path.join(a.dir, f)}")
    print(f"  notes info: {rec.paths['json']}")
    for name, err in meta.get("errors", {}).items():
        print(f"  {name} track failed: {err}")
    return 1 if meta.get("errors") else 0


if __name__ == "__main__":
    sys.exit(main())
