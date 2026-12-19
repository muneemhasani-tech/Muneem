"""ZeroBrain dictation (Windows). Replaces Wispr Flow.

Hold the hotkey (Right Ctrl by default), speak, let go: the speech is transcribed and the
text is pasted where your cursor is. Your old clipboard text is put back afterwards.

    python dictate.py                  # settings from dictate.toml, .env and the environment
    python dictate.py --lang bn        # Bangla (best through Groq; local Whisper is weak at Bangla)
    python dictate.py --backend groq --hotkey "right alt"
    python dictate.py --check          # show the settings and which transcribers are ready, then exit

Transcribers: local faster-whisper or Moonshine (if installed), or Groq's Whisper API when
GROQ_API_KEY is set. Nothing you say is saved to disk.
"""
from __future__ import annotations

import argparse
import json
import os
import queue
import sys
import tempfile
import threading
import time
import uuid
import importlib.util
import urllib.error
import urllib.request
from dataclasses import dataclass, field, fields
from typing import Callable, Dict, List, Optional, Protocol, Tuple

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import zbaudio as za  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
GROQ_URL = "https://api.groq.com/openai/v1/audio/transcriptions"
# Model ids from console.groq.com/docs/speech-to-text (read Dec 2026). large-v3 is the more
# accurate one, which matters for Bangla; turbo is faster and fine for English.
GROQ_MODEL_EN = "whisper-large-v3-turbo"
GROQ_MODEL_BN = "whisper-large-v3"
GROQ_MAX_BYTES = 25 * 1024 * 1024  # free tier upload limit

BACKENDS = ("faster-whisper", "moonshine", "groq")
AUTO_ORDER = {
    # English: fast local models first (private, free), Groq as the fallback.
    "en": ["moonshine", "faster-whisper", "groq"],
    # Bangla: Moonshine has no Bangla; stock local Whisper is weak, so Groq's large-v3 first.
    "bn": ["groq", "faster-whisper"],
}
FW_SIZES = ("tiny", "tiny.en", "base", "base.en", "small", "small.en", "medium", "medium.en",
            "large-v3", "large-v3-turbo", "distil-large-v3", "distil-small.en", "distil-medium.en")
MOONSHINE_MODELS = ("moonshine/tiny", "moonshine/base")

# Hotkey names people write -> pynput's Key names.
HOTKEY_ALIASES = {
    "right ctrl": "ctrl_r", "rctrl": "ctrl_r", "right control": "ctrl_r", "ctrl_r": "ctrl_r",
    "right alt": "alt_r", "ralt": "alt_r", "alt_r": "alt_r", "alt gr": "alt_gr", "altgr": "alt_gr",
    "right shift": "shift_r", "rshift": "shift_r", "shift_r": "shift_r",
    "caps lock": "caps_lock", "capslock": "caps_lock", "scroll lock": "scroll_lock",
    "pause": "pause", "insert": "insert", "menu": "menu", "apps": "menu",
}
HOTKEY_ALIASES.update({f"f{i}": f"f{i}" for i in range(1, 25)})


# ---------------------------------------------------------------- config

@dataclass
class Config:
    hotkey: str = "ctrl_r"
    language: str = "en"
    backend: str = "auto"           # auto | faster-whisper | moonshine | groq
    fallback: bool = True           # try the other ready transcribers if the chosen one fails
    model: str = ""                 # faster-whisper size; "" = base.en (en) or small (bn)
    moonshine_model: str = "moonshine/base"
    cpu_threads: int = 0            # 0 = let faster-whisper decide
    groq_model: str = ""            # "" = whisper-large-v3-turbo (en) or whisper-large-v3 (bn)
    groq_url: str = GROQ_URL
    groq_timeout_s: float = 30.0
    output: str = "paste"           # paste | type
    restore_clipboard: bool = True
    restore_delay_ms: int = 300
    trailing_space: bool = True
    cancel_on_other_key: bool = True  # Right Ctrl + C etc. is a shortcut, not dictation
    silence_threshold_db: float = -40.0
    capture_rate: int = 48000
    max_seconds: float = 120.0
    groq_api_key: str = field(default="", repr=False)

    def resolved_model(self) -> str:
        return self.model or ("base.en" if self.language == "en" else "small")

    def resolved_groq_model(self) -> str:
        return self.groq_model or (GROQ_MODEL_EN if self.language == "en" else GROQ_MODEL_BN)


def normalize_hotkey(name: str) -> str:
    key = " ".join(str(name).strip().lower().replace("-", " ").split())
    if key in HOTKEY_ALIASES:
        return HOTKEY_ALIASES[key]
    if key.replace(" ", "_") in HOTKEY_ALIASES.values():
        return key.replace(" ", "_")
    raise ValueError(f"unknown hotkey {name!r}; try 'right ctrl', 'right alt', 'caps lock' or f1..f24")


def _to_bool(v) -> bool:
    if isinstance(v, bool):
        return v
    s = str(v).strip().lower()
    if s in ("1", "true", "yes", "on"):
        return True
    if s in ("0", "false", "no", "off"):
        return False
    raise ValueError(f"not a yes/no value: {v!r}")


def read_dotenv(path: str) -> Dict[str, str]:
    """KEY=VALUE lines; # comments, blank lines, 'export ' and quotes allowed."""
    out: Dict[str, str] = {}
    if not os.path.exists(path):
        return out
    with open(path, encoding="utf-8-sig") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            if line.startswith("export "):
                line = line[7:]
            k, v = line.split("=", 1)
            v = v.strip()
            if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
                v = v[1:-1]
            out[k.strip()] = v
    return out


def load_config(file_values: Optional[dict] = None, env: Optional[dict] = None,
                cli: Optional[dict] = None) -> Config:
    """Merge settings: dictate.toml < environment < command line. Raises ValueError if bad."""
    env = env or {}
    merged: dict = {}
    names = {f.name: f for f in fields(Config)}
    for k, v in (file_values or {}).items():
        k = k.replace("-", "_")
        if k not in names or k == "groq_api_key":
            raise ValueError(f"unknown setting in dictate.toml: {k}")
        merged[k] = v
    env_map = {"ZB_DICTATE_HOTKEY": "hotkey", "ZB_DICTATE_LANGUAGE": "language",
               "ZB_DICTATE_BACKEND": "backend", "ZB_DICTATE_MODEL": "model",
               "ZB_DICTATE_OUTPUT": "output", "GROQ_API_KEY": "groq_api_key"}
    for ek, k in env_map.items():
        if env.get(ek):
            merged[k] = env[ek]
    for k, v in (cli or {}).items():
        if v is not None:
            merged[k] = v
    cfg = Config()
    for k, v in merged.items():
        cur = getattr(cfg, k)
        if isinstance(cur, bool):
            v = _to_bool(v)
        elif isinstance(cur, int):
            v = int(v)
        elif isinstance(cur, float):
            v = float(v)
        else:
            v = str(v).strip()
        setattr(cfg, k, v)
    cfg.hotkey = normalize_hotkey(cfg.hotkey)
    cfg.language = cfg.language.lower()
    if cfg.language not in ("en", "bn"):
        raise ValueError("language must be en or bn")
    cfg.backend = cfg.backend.lower()
    if cfg.backend != "auto" and cfg.backend not in BACKENDS:
        raise ValueError(f"backend must be auto or one of {', '.join(BACKENDS)}")
    if cfg.output not in ("paste", "type"):
        raise ValueError("output must be paste or type")
    if cfg.resolved_model() not in FW_SIZES:
        raise ValueError(f"model must be one of {', '.join(FW_SIZES)}")
    if cfg.language == "bn" and cfg.resolved_model().endswith(".en"):
        raise ValueError(f"model {cfg.resolved_model()} is English-only; use small or medium for Bangla")
    if cfg.moonshine_model not in MOONSHINE_MODELS:
        raise ValueError(f"moonshine_model must be one of {', '.join(MOONSHINE_MODELS)}")
    if cfg.language == "bn" and cfg.backend == "moonshine":
        raise ValueError("Moonshine has no Bangla model; use groq or faster-whisper for bn")
    if not (0 <= cfg.restore_delay_ms <= 5000):
        raise ValueError("restore_delay_ms must be 0 to 5000")
    if not (1 <= cfg.max_seconds <= 600):
        raise ValueError("max_seconds must be 1 to 600")
    if not cfg.groq_url.startswith("https://"):
        raise ValueError("groq_url must start with https://")
    return cfg


def read_toml(path: str) -> dict:
    if not os.path.exists(path):
        return {}
    import tomllib  # Python 3.11+
    with open(path, "rb") as f:
        return tomllib.load(f)


# ---------------------------------------------------------------- transcribers

class TranscribeError(Exception):
    pass


class Backend(Protocol):
    name: str

    def ready(self) -> Tuple[bool, str]: ...
    def prepare(self) -> None: ...
    def transcribe(self, audio: np.ndarray, language: str) -> str: ...


def module_installed(name: str) -> bool:
    try:
        return importlib.util.find_spec(name) is not None
    except (ImportError, ValueError):
        return False


class FasterWhisperBackend:
    name = "faster-whisper"

    def __init__(self, model: str, cpu_threads: int = 0, has_module=module_installed):
        self.model_name = model
        self.cpu_threads = cpu_threads
        self.has_module = has_module
        self._model = None

    def ready(self) -> Tuple[bool, str]:
        if not self.has_module("faster_whisper"):
            return False, "faster-whisper not installed"
        return True, f"local, model {self.model_name}, int8 on CPU"

    def prepare(self) -> None:
        if self._model is None:
            from faster_whisper import WhisperModel  # lazy
            self._model = WhisperModel(self.model_name, device="cpu", compute_type="int8",
                                       cpu_threads=self.cpu_threads)

    def transcribe(self, audio: np.ndarray, language: str) -> str:
        self.prepare()
        segments, _info = self._model.transcribe(np.asarray(audio, dtype=np.float32), language=language,
                                                 beam_size=1, condition_on_previous_text=False,
                                                 vad_filter=False)
        return "".join(s.text for s in segments).strip()


class MoonshineBackend:
    name = "moonshine"

    def __init__(self, model: str, has_module=module_installed):
        self.model_name = model
        self.has_module = has_module
        self._mod = None

    def ready(self) -> Tuple[bool, str]:
        if not self.has_module("moonshine_onnx"):
            return False, "useful-moonshine-onnx not installed"
        return True, f"local, {self.model_name}, English only"

    def prepare(self) -> None:
        if self._mod is None:
            import moonshine_onnx  # lazy
            self._mod = moonshine_onnx

    def transcribe(self, audio: np.ndarray, language: str) -> str:
        if language != "en":
            raise TranscribeError("Moonshine is English only")
        self.prepare()
        fd, path = tempfile.mkstemp(suffix=".wav")
        try:
            with os.fdopen(fd, "wb") as f:
                f.write(za.wav_bytes(audio))
            result = self._mod.transcribe(path, self.model_name)
        finally:
            try:
                os.remove(path)
            except OSError:
                pass
        if isinstance(result, (list, tuple)):
            return " ".join(str(r).strip() for r in result).strip()
        return str(result).strip()


HttpPost = Callable[[str, Dict[str, str], bytes, float], Tuple[int, bytes]]


def urllib_post(url: str, headers: Dict[str, str], body: bytes, timeout: float) -> Tuple[int, bytes]:
    req = urllib.request.Request(url, data=body, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def build_groq_request(wav: bytes, model: str, language: str, api_key: str, url: str = GROQ_URL,
                       boundary: Optional[str] = None) -> Tuple[str, Dict[str, str], bytes]:
    """multipart/form-data for Groq's OpenAI-compatible /audio/transcriptions."""
    if not api_key:
        raise TranscribeError("GROQ_API_KEY is not set")
    boundary = boundary or ("zb" + uuid.uuid4().hex)
    parts = []
    for name, value in (("model", model), ("language", language), ("response_format", "json"),
                        ("temperature", "0")):
        parts.append(f"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n"
                     f"{value}\r\n".encode())
    parts.append(f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\n"
                 f"Content-Type: audio/wav\r\n\r\n".encode() + wav + b"\r\n")
    parts.append(f"--{boundary}--\r\n".encode())
    body = b"".join(parts)
    headers = {
        "Authorization": f"Bearer {api_key}",
        "Content-Type": f"multipart/form-data; boundary={boundary}",
        "Accept": "application/json",
        "User-Agent": "zerobrain-dictate/1",
    }
    return url, headers, body


def parse_groq_response(status: int, body: bytes) -> str:
    try:
        data = json.loads(body.decode("utf-8") or "{}")
    except (UnicodeDecodeError, json.JSONDecodeError):
        data = None
    if status != 200:
        msg = ""
        if isinstance(data, dict):
            err = data.get("error")
            msg = err.get("message", "") if isinstance(err, dict) else str(err or "")
        raise TranscribeError(f"Groq HTTP {status}" + (f": {msg}" if msg else ""))
    if not isinstance(data, dict) or not isinstance(data.get("text"), str):
        raise TranscribeError("Groq answered without a text field")
    return data["text"].strip()


class GroqBackend:
    name = "groq"

    def __init__(self, api_key: str, model: str, url: str = GROQ_URL, timeout_s: float = 30.0,
                 http: HttpPost = urllib_post):
        self.api_key = api_key
        self.model = model
        self.url = url
        self.timeout_s = timeout_s
        self.http = http

    def ready(self) -> Tuple[bool, str]:
        if not self.api_key:
            return False, "GROQ_API_KEY not set"
        return True, f"Groq cloud, {self.model}"

    def prepare(self) -> None:
        pass

    def transcribe(self, audio: np.ndarray, language: str) -> str:
        wav = za.wav_bytes(audio)
        if len(wav) > GROQ_MAX_BYTES:
            raise TranscribeError("clip too long for Groq's 25 MB limit")
        url, headers, body = build_groq_request(wav, self.model, language, self.api_key, self.url)
        status, resp = self.http(url, headers, body, self.timeout_s)
        return parse_groq_response(status, resp)


def make_backend(name: str, cfg: Config, has_module=module_installed, http: HttpPost = urllib_post):
    if name == "faster-whisper":
        return FasterWhisperBackend(cfg.resolved_model(), cfg.cpu_threads, has_module)
    if name == "moonshine":
        return MoonshineBackend(cfg.moonshine_model, has_module)
    if name == "groq":
        return GroqBackend(cfg.groq_api_key, cfg.resolved_groq_model(), cfg.groq_url, cfg.groq_timeout_s, http)
    raise ValueError(name)


def select_backends(cfg: Config, has_module=module_installed, http: HttpPost = urllib_post):
    """Returns (ready backends in the order to try, {name: why it was skipped})."""
    if cfg.backend == "auto":
        order = list(AUTO_ORDER[cfg.language])
    else:
        order = [cfg.backend]
        if cfg.fallback:
            order += [n for n in AUTO_ORDER[cfg.language] if n != cfg.backend]
    chosen, skipped = [], {}
    for name in order:
        b = make_backend(name, cfg, has_module, http)
        ok, why = b.ready()
        if ok:
            chosen.append(b)
        else:
            skipped[name] = why
    return chosen, skipped


@dataclass
class Result:
    text: str
    backend: str
    seconds: float
    errors: List[str]


def transcribe_with_fallback(backends: list, audio: np.ndarray, language: str,
                             clock: Callable[[], float] = time.perf_counter) -> Result:
    errors = []
    for b in backends:
        t0 = clock()
        try:
            text = b.transcribe(audio, language)
            return Result(text, b.name, clock() - t0, errors)
        except Exception as e:  # try the next one
            errors.append(f"{b.name}: {e}")
    raise TranscribeError("all transcribers failed: " + "; ".join(errors) if errors
                          else "no transcriber is ready")


def clean_text(text: str, trailing_space: bool) -> str:
    t = " ".join(text.split())
    if t and trailing_space:
        t += " "
    return t


# ---------------------------------------------------------------- output (clipboard, keys)

class Clipboard(Protocol):
    def get(self) -> str: ...
    def set(self, text: str) -> None: ...


class Keys(Protocol):
    def paste(self) -> None: ...      # send Ctrl+V to the active window
    def type(self, text: str) -> None: ...


def output_text(text: str, clipboard: Clipboard, keys: Keys, mode: str = "paste", restore: bool = True,
                restore_delay_s: float = 0.3, settle_s: float = 0.03,
                sleep: Callable[[float], None] = time.sleep) -> str:
    """Put text into the active window. Returns how: 'pasted', 'pasted+restored' or 'typed'.

    Order: save the old clipboard, put our text on it, press Ctrl+V, wait for the target app
    to read it, and only then put the old text back, and only if the clipboard still holds
    our text (if you copied something new meanwhile, that is kept). Only text clipboard
    content can be saved; an image on the clipboard is replaced.
    """
    if not text:
        return "nothing"
    if mode == "type":
        keys.type(text)
        return "typed"
    try:
        old = clipboard.get()
    except Exception:
        old = None
    try:
        clipboard.set(text)
    except Exception:
        keys.type(text)  # clipboard locked by another app: type it instead
        return "typed"
    sleep(settle_s)
    keys.paste()
    if not restore or not old:
        return "pasted"
    sleep(restore_delay_s)
    try:
        if clipboard.get() == text:
            clipboard.set(old)
            return "pasted+restored"
    except Exception:
        pass
    return "pasted"


class PyperclipClipboard:
    def __init__(self):
        import pyperclip  # lazy
        self._p = pyperclip

    def get(self) -> str:
        return self._p.paste() or ""

    def set(self, text: str) -> None:
        self._p.copy(text)


class PynputKeys:
    def __init__(self):
        from pynput.keyboard import Controller, Key  # lazy
        self._c = Controller()
        self._Key = Key

    def paste(self) -> None:
        with self._c.pressed(self._Key.ctrl):
            self._c.press("v")
            self._c.release("v")

    def type(self, text: str) -> None:
        self._c.type(text)


# ---------------------------------------------------------------- microphone

class Mic(Protocol):
    def start(self) -> None: ...
    def stop(self) -> np.ndarray: ...     # 16 kHz mono float32
    def cancel(self) -> None: ...


class SoundcardMic:
    """Opens the default mic while the key is held; returns 16 kHz mono audio."""

    def __init__(self, capture_rate: int = 48000, block_s: float = 0.05, max_seconds: float = 120.0):
        import soundcard  # lazy
        import warnings
        warnings.filterwarnings("ignore", message=".*data discontinuity.*")
        self.sc = soundcard
        self.rate = capture_rate
        self.block = max(1, int(capture_rate * block_s))
        self.max_blocks = int(max_seconds / block_s)
        self._blocks: List[np.ndarray] = []
        self._stop = threading.Event()
        self._thread: Optional[threading.Thread] = None
        self.error: Optional[BaseException] = None

    def start(self) -> None:
        self._blocks = []
        self._stop.clear()
        self.error = None
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def _run(self) -> None:
        try:
            if sys.platform == "win32":
                import ctypes
                ctypes.windll.ole32.CoInitializeEx(None, 0)
            with self.sc.default_microphone().recorder(samplerate=self.rate) as rec:
                while not self._stop.is_set() and len(self._blocks) < self.max_blocks:
                    self._blocks.append(za.to_mono(rec.record(numframes=self.block)))
        except BaseException as e:
            self.error = e

    def stop(self) -> np.ndarray:
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=2.0)
        if self.error:
            raise self.error
        if not self._blocks:
            return np.zeros(0, dtype=np.float32)
        return za.resample(np.concatenate(self._blocks), self.rate, za.TARGET_RATE)

    def cancel(self) -> None:
        self._stop.set()


# ---------------------------------------------------------------- hold-to-talk logic

class PushToTalk:
    """Key events in, actions out: 'start', 'stop', 'cancel' or None.

    Key repeat while held is ignored. Another key pressed while the hotkey is down means a
    shortcut such as Right Ctrl + C, so the recording is cancelled (if cancel_on_other_key).
    """

    def __init__(self, hotkey: str, cancel_on_other_key: bool = True):
        self.hotkey = hotkey
        self.cancel_on_other_key = cancel_on_other_key
        self.held = False
        self.cancelled = False

    def key_down(self, key: str) -> Optional[str]:
        if key == self.hotkey:
            if self.held:
                return None  # auto-repeat
            self.held, self.cancelled = True, False
            return "start"
        if self.held and not self.cancelled and self.cancel_on_other_key:
            self.cancelled = True
            return "cancel"
        return None

    def key_up(self, key: str) -> Optional[str]:
        if key != self.hotkey or not self.held:
            return None
        self.held = False
        if self.cancelled:
            return None
        return "stop"


def pynput_key_name(key) -> str:
    name = getattr(key, "name", None)
    if name:
        return name
    char = getattr(key, "char", None)
    if char:
        return char.lower()
    return f"vk{getattr(key, 'vk', '?')}"


# ---------------------------------------------------------------- the app

class DictationApp:
    def __init__(self, cfg: Config, mic: Mic, backends: list, clipboard: Clipboard, keys: Keys,
                 out: Callable[[str], None] = None, clock: Callable[[], float] = time.perf_counter,
                 sleep: Callable[[float], None] = time.sleep):
        self.cfg = cfg
        self.mic = mic
        self.backends = backends
        self.clipboard = clipboard
        self.keys = keys
        self.out = out or (lambda s: print(s, flush=True))
        self.clock = clock
        self.sleep = sleep
        self.ptt = PushToTalk(cfg.hotkey, cfg.cancel_on_other_key)
        self.busy = threading.Event()
        self.jobs: "queue.Queue[Tuple[np.ndarray, float]]" = queue.Queue()
        self._recording = False
        self._t_press = 0.0

    # called from the keyboard listener thread: keep it quick
    def on_key_down(self, key: str) -> None:
        action = self.ptt.key_down(key)
        if action == "start":
            if self.busy.is_set():
                self.out("  (still working on the last one)")
                return
            self._t_press = self.clock()
            self.mic.start()
            self._recording = True
            self.out("● listening...")
        elif action == "cancel" and self._recording:
            self.mic.cancel()
            self._recording = False
            self.out("  cancelled (another key was pressed)")

    def on_key_up(self, key: str) -> None:
        if self.ptt.key_up(key) == "stop" and self._recording:
            self._recording = False
            t_release = self.clock()
            try:
                audio = self.mic.stop()
            except Exception as e:
                self.out(f"  microphone error: {e}")
                return
            self.busy.set()
            self.jobs.put((audio, t_release))

    def process(self, audio: np.ndarray, t_release: float) -> Optional[str]:
        """Trim, transcribe, output. Prints the time each step took. Returns the text."""
        try:
            t0 = self.clock()
            held_s = len(audio) / za.TARGET_RATE
            trimmed = za.trim_silence(audio, za.TARGET_RATE, self.cfg.silence_threshold_db)
            t_trim = self.clock()
            if trimmed.size == 0:
                self.out(f"  no speech heard ({held_s:.1f} s of audio)")
                return None
            try:
                res = transcribe_with_fallback(self.backends, trimmed, self.cfg.language, self.clock)
            except TranscribeError as e:
                self.out(f"  {e}")
                return None
            for err in res.errors:
                self.out(f"  fell back: {err}")
            text = clean_text(res.text, self.cfg.trailing_space)
            t_tx = self.clock()
            how = output_text(text, self.clipboard, self.keys, self.cfg.output, self.cfg.restore_clipboard,
                              self.cfg.restore_delay_ms / 1000.0, sleep=self.sleep)
            t_out = self.clock()
            self.out(f"  {held_s:.1f} s audio -> {len(trimmed) / za.TARGET_RATE:.1f} s after trim | "
                     f"stop mic {(t0 - t_release) * 1000:.0f} ms | trim {(t_trim - t0) * 1000:.0f} ms | "
                     f"{res.backend} {res.seconds * 1000:.0f} ms | {how} {(t_out - t_tx) * 1000:.0f} ms | "
                     f"release to text {(t_out - t_release) * 1000:.0f} ms")
            self.out(f"  \u2192 {text.strip()}" if text else "  (empty transcript)")
            return text
        finally:
            self.busy.clear()

    def worker(self) -> None:
        while True:
            audio, t_release = self.jobs.get()
            if audio is None:
                return
            self.process(audio, t_release)


# ---------------------------------------------------------------- command line

def parse_cli(argv) -> argparse.Namespace:
    p = argparse.ArgumentParser(description="ZeroBrain hold-to-talk dictation")
    p.add_argument("--config", default=os.path.join(HERE, "dictate.toml"))
    p.add_argument("--env-file", default=os.path.join(HERE, ".env"))
    p.add_argument("--hotkey")
    p.add_argument("--lang", dest="language", choices=["en", "bn"])
    p.add_argument("--backend", choices=["auto", *BACKENDS])
    p.add_argument("--model", help="faster-whisper size, e.g. base.en, small")
    p.add_argument("--output", choices=["paste", "type"])
    p.add_argument("--check", action="store_true", help="show settings and ready transcribers, then exit")
    return p.parse_args(argv)


def config_from_cli(a: argparse.Namespace, environ: Optional[dict] = None) -> Config:
    env = dict(read_dotenv(a.env_file))
    env.update({k: v for k, v in (os.environ if environ is None else environ).items() if v})
    cli = {"hotkey": a.hotkey, "language": a.language, "backend": a.backend, "model": a.model,
           "output": a.output}
    return load_config(read_toml(a.config), env, cli)


def main(argv=None) -> int:
    a = parse_cli(sys.argv[1:] if argv is None else argv)
    try:
        cfg = config_from_cli(a)
    except ValueError as e:
        print(f"Settings problem: {e}")
        return 2
    backends, skipped = select_backends(cfg)
    print(f"Hotkey: {cfg.hotkey} (hold to talk)   language: {cfg.language}   output: {cfg.output}")
    for b in backends:
        print(f"  ready:   {b.name} ({b.ready()[1]})")
    for name, why in skipped.items():
        print(f"  skipped: {name} ({why})")
    if not backends:
        print("No transcriber is ready: pip install faster-whisper, or set GROQ_API_KEY.")
        return 2
    if a.check:
        return 0
    try:
        from pynput import keyboard
        mic = SoundcardMic(cfg.capture_rate, max_seconds=cfg.max_seconds)
        app = DictationApp(cfg, mic, backends, PyperclipClipboard(), PynputKeys())
    except ImportError as e:
        print(f"Missing package ({e.name}): pip install -r requirements-dictate.txt")
        return 2
    first = backends[0]
    t0 = time.perf_counter()
    try:
        first.prepare()  # load the local model now, not on the first press
        print(f"Loaded {first.name} in {time.perf_counter() - t0:.1f} s.")
    except Exception as e:
        print(f"Could not load {first.name}: {e} (will try the next one when needed)")
    threading.Thread(target=app.worker, daemon=True).start()
    listener = keyboard.Listener(on_press=lambda k: app.on_key_down(pynput_key_name(k)),
                                 on_release=lambda k: app.on_key_up(pynput_key_name(k)))
    listener.start()
    print("Ready. Hold the hotkey, speak, let go. Ctrl+C here to quit.")
    try:
        while listener.is_alive():
            listener.join(0.5)
    except KeyboardInterrupt:
        pass
    listener.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
