"""Shared audio helpers for the ZeroBrain desktop tools (recorder.py, dictate.py).

Everything here is plain Python plus numpy, with no device or OS calls, so it runs and is
tested on Linux. The Windows-only parts (sound devices, hotkey, clipboard, typing) live in
the two programs behind small interfaces.
"""
from __future__ import annotations

import io
import json
import math
import os
import struct
import threading
import wave
from datetime import datetime
from typing import Optional

import numpy as np

TARGET_RATE = 16000  # what Whisper-family models want
SILENT_DB = -55.0    # at or below this a track counts as "no sound"


# ---------------------------------------------------------------- downmix and samples

def to_mono(block: np.ndarray) -> np.ndarray:
    """(frames,) or (frames, channels) float audio -> (frames,) float32 by averaging channels."""
    a = np.asarray(block, dtype=np.float32)
    if a.ndim == 1:
        return a
    if a.ndim != 2:
        raise ValueError(f"audio block must be 1-D or 2-D, got shape {a.shape}")
    if a.shape[1] == 1:
        return a[:, 0].copy()
    return a.mean(axis=1, dtype=np.float32)


def float_to_pcm16(x: np.ndarray) -> bytes:
    """float audio in [-1, 1] -> little-endian 16-bit PCM bytes (clipped)."""
    a = np.clip(np.asarray(x, dtype=np.float32), -1.0, 1.0)
    return np.round(a * 32767.0).astype("<i2").tobytes()


def pcm16_to_float(b: bytes) -> np.ndarray:
    return np.frombuffer(b, dtype="<i2").astype(np.float32) / 32767.0


# ---------------------------------------------------------------- resampling

def _lowpass_taps(cutoff: float, taps: int) -> np.ndarray:
    """Windowed-sinc low-pass. cutoff is a fraction of the input rate (0 < cutoff < 0.5)."""
    n = np.arange(taps) - (taps - 1) / 2.0
    h = np.sinc(2.0 * cutoff * n) * np.hamming(taps)
    return (h / h.sum()).astype(np.float32)


class StreamResampler:
    """Resample a stream block by block (anti-alias FIR, then linear interpolation).

    Feeding the stream in chunks gives the same output as feeding it in one piece, so a
    recorder can resample each block as it arrives.
    """

    def __init__(self, src_rate: int, dst_rate: int = TARGET_RATE, taps: int = 63):
        if src_rate <= 0 or dst_rate <= 0:
            raise ValueError("sample rates must be positive")
        self.src_rate = int(src_rate)
        self.dst_rate = int(dst_rate)
        self.step = self.src_rate / self.dst_rate
        self._h: Optional[np.ndarray] = None
        if self.dst_rate < self.src_rate:
            self._h = _lowpass_taps(0.5 * self.dst_rate / self.src_rate * 0.9, taps)
            self._tail = np.zeros(taps - 1, dtype=np.float32)
        self._last = np.zeros(0, dtype=np.float32)
        self._t = 0.0

    def process(self, x: np.ndarray) -> np.ndarray:
        x = np.asarray(x, dtype=np.float32)
        if x.ndim != 1:
            raise ValueError("StreamResampler.process takes mono audio; call to_mono first")
        if self.src_rate == self.dst_rate:
            return x.copy()
        if self._h is not None:
            buf_in = np.concatenate([self._tail, x])
            f = np.convolve(buf_in, self._h, mode="valid").astype(np.float32)
            self._tail = buf_in[len(buf_in) - (len(self._h) - 1):]
        else:
            f = x
        buf = np.concatenate([self._last, f])
        if len(buf) < 2:
            self._last = buf
            return np.zeros(0, dtype=np.float32)
        last_idx = len(buf) - 1
        count = int(math.floor((last_idx - self._t) / self.step)) + 1 if self._t <= last_idx else 0
        if count <= 0:
            ts = np.zeros(0)
        else:
            ts = self._t + self.step * np.arange(count)
        out = np.interp(ts, np.arange(len(buf)), buf).astype(np.float32)
        self._t = self._t + self.step * count - last_idx
        self._last = buf[-1:]
        return out


def resample(x: np.ndarray, src_rate: int, dst_rate: int = TARGET_RATE) -> np.ndarray:
    """One-shot resample of mono audio."""
    return StreamResampler(src_rate, dst_rate).process(x)


# ---------------------------------------------------------------- level meter

def rms_db(x: np.ndarray) -> float:
    """RMS level in dBFS (full-scale sine is about -3 dB). Empty or silent -> -120."""
    a = np.asarray(x, dtype=np.float64)
    if a.size == 0:
        return -120.0
    r = math.sqrt(float(np.mean(a * a)))
    if r <= 1e-6:
        return -120.0
    return max(-120.0, 20.0 * math.log10(r))


def meter_bar(db: float, width: int = 20, floor_db: float = -60.0) -> str:
    """Draw a level as a bar: '#' filled, '.' empty, floor_db..0 dB across the width."""
    frac = (min(0.0, max(floor_db, db)) - floor_db) / -floor_db
    filled = int(round(frac * width))
    return "#" * filled + "." * (width - filled)


def format_meter(levels: dict, elapsed_s: float, width: int = 20) -> str:
    """One status line, e.g. 'REC 00:01:05  me [#####......] -31 dB  them [....] no sound'.

    levels maps a track name to its dB, or to None when the track has sent no data lately.
    """
    hh, rem = divmod(int(elapsed_s), 3600)
    mm, ss = divmod(rem, 60)
    parts = [f"REC {hh:02d}:{mm:02d}:{ss:02d}"]
    for name, db in levels.items():
        if db is None:
            parts.append(f"{name} [{'.' * width}] no data ")
        elif db <= SILENT_DB:
            parts.append(f"{name} [{meter_bar(db, width)}] no sound")
        else:
            parts.append(f"{name} [{meter_bar(db, width)}] {db:5.0f} dB")
    return "  ".join(parts)


# ---------------------------------------------------------------- silence trimming

def trim_silence(x: np.ndarray, rate: int = TARGET_RATE, threshold_db: float = -40.0,
                 frame_ms: int = 30, pad_ms: int = 200, max_gap_ms: Optional[int] = 600) -> np.ndarray:
    """Cut silence from the start and end (keeping pad_ms), and shorten pauses inside the
    speech that are longer than max_gap_ms down to max_gap_ms (None keeps them whole).

    Speech frames are 30 ms frames whose RMS is at or above threshold_db. Returns an empty
    array when no frame is speech, so the caller can skip sending silence to a transcriber
    (Whisper tends to invent text on silence).
    """
    a = np.asarray(x, dtype=np.float32)
    flen = max(1, int(rate * frame_ms / 1000))
    nframes = len(a) // flen + (1 if len(a) % flen else 0)
    if nframes == 0:
        return np.zeros(0, dtype=np.float32)
    voiced = np.array([rms_db(a[i * flen:(i + 1) * flen]) >= threshold_db for i in range(nframes)])
    if not voiced.any():
        return np.zeros(0, dtype=np.float32)
    pad = int(math.ceil(pad_ms / frame_ms))
    idx = np.flatnonzero(voiced)
    keep = np.zeros(nframes, dtype=bool)
    for i in idx:  # keep a little room around every voiced frame
        keep[max(0, i - pad):min(nframes, i + pad + 1)] = True
    keep[idx[0]:idx[-1] + 1] = True  # pauses inside the speech are kept...
    if max_gap_ms is not None:      # ...but a long one is cut down to max_gap_ms
        max_gap = max(1, int(math.ceil(max_gap_ms / frame_ms)))
        run_start = None
        for i in range(idx[0], idx[-1] + 1):
            if not voiced[i]:
                if run_start is None:
                    run_start = i
                continue
            if run_start is not None and i - run_start > max_gap:
                head = max_gap // 2
                keep[run_start:i] = False
                keep[run_start:run_start + head] = True
                keep[i - (max_gap - head):i] = True
            run_start = None
    pieces = [a[i * flen:(i + 1) * flen] for i in range(nframes) if keep[i]]
    return np.concatenate(pieces).astype(np.float32) if pieces else np.zeros(0, dtype=np.float32)


# ---------------------------------------------------------------- WAV files

def wav_bytes(x: np.ndarray, rate: int = TARGET_RATE) -> bytes:
    """Mono float audio -> a complete 16-bit WAV file in memory."""
    bio = io.BytesIO()
    with wave.open(bio, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(float_to_pcm16(x))
    return bio.getvalue()


def _wav_header(rate: int, data_bytes: int, channels: int = 1, width: int = 2) -> bytes:
    return (b"RIFF" + struct.pack("<I", 36 + data_bytes) + b"WAVE"
            + b"fmt " + struct.pack("<IHHIIHH", 16, 1, channels, rate, rate * channels * width,
                                    channels * width, width * 8)
            + b"data" + struct.pack("<I", data_bytes))


class ChunkedWavWriter:
    """Mono 16-bit WAV writer that keeps the file valid after every chunk.

    After each write the RIFF and data sizes in the header are patched and the file is
    flushed (and fsynced every `fsync_every` writes), so if the program or the laptop
    crashes, the file still opens and holds everything up to the last chunk.
    Thread-safe; writes after close() are ignored.
    """

    def __init__(self, path: str, rate: int = TARGET_RATE, fsync_every: int = 1):
        self.path = path
        self.rate = rate
        self.fsync_every = max(1, fsync_every)
        self.frames = 0
        self._writes = 0
        self._lock = threading.Lock()
        self._f = open(path, "wb")
        self._f.write(_wav_header(rate, 0))
        self._f.flush()
        self.closed = False

    @property
    def seconds(self) -> float:
        return self.frames / self.rate

    def write(self, x: np.ndarray) -> None:
        data = float_to_pcm16(x)
        if not data:
            return
        with self._lock:
            if self.closed:
                return
            self._f.seek(0, os.SEEK_END)
            self._f.write(data)
            self.frames += len(data) // 2
            self._patch()
            self._writes += 1
            self._f.flush()
            if self._writes % self.fsync_every == 0:
                try:
                    os.fsync(self._f.fileno())
                except OSError:
                    pass

    def pad_to(self, frames: int) -> int:
        """Append silence until the file holds `frames` frames. Returns frames added."""
        with self._lock:
            missing = frames - self.frames
        if missing <= 0:
            return 0
        self.write(np.zeros(missing, dtype=np.float32))
        return missing

    def _patch(self) -> None:
        data_bytes = self.frames * 2
        self._f.seek(4)
        self._f.write(struct.pack("<I", 36 + data_bytes))
        self._f.seek(40)
        self._f.write(struct.pack("<I", data_bytes))
        self._f.seek(0, os.SEEK_END)

    def close(self) -> None:
        with self._lock:
            if self.closed:
                return
            self.closed = True
            self._patch()
            self._f.flush()
            try:
                os.fsync(self._f.fileno())
            except OSError:
                pass
            self._f.close()


# ---------------------------------------------------------------- names and sidecar

def make_stamp(now: datetime, folder: str) -> str:
    """'20261219-153012' from the local time; adds -2, -3... if files with that stamp exist."""
    base = now.strftime("%Y%m%d-%H%M%S")
    stamp, n = base, 1
    while any(os.path.exists(os.path.join(folder, stamp + suffix))
              for suffix in ("-me.wav", "-them.wav", ".json")):
        n += 1
        stamp = f"{base}-{n}"
    return stamp


def track_paths(folder: str, stamp: str) -> dict:
    return {
        "me": os.path.join(folder, f"{stamp}-me.wav"),
        "them": os.path.join(folder, f"{stamp}-them.wav"),
        "json": os.path.join(folder, f"{stamp}.json"),
    }


def iso(dt: datetime) -> str:
    """ISO 8601 with the local UTC offset, to the second."""
    if dt.tzinfo is None:
        dt = dt.astimezone()
    return dt.isoformat(timespec="seconds")


def write_sidecar(path: str, data: dict) -> None:
    """Write JSON atomically (temp file then rename), so a reader never sees half a file."""
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
        f.write("\n")
    os.replace(tmp, path)


def sidecar(title: str, start: datetime, end: Optional[datetime], tracks: dict,
            rate: int = TARGET_RATE, stopped_by: Optional[str] = None) -> dict:
    """The <stamp>.json the daemon reads. end is null while recording is still going."""
    d = {
        "title": title,
        "start": iso(start),
        "end": iso(end) if end is not None else None,
        "sample_rate": rate,
        "tracks": {k: os.path.basename(v) for k, v in tracks.items()},
    }
    if end is not None:
        d["duration_seconds"] = round((end - start).total_seconds(), 1)
    if stopped_by:
        d["stopped_by"] = stopped_by
    return d
