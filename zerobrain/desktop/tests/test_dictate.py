import json
import os
import sys
import wave
import io

import numpy as np
import pytest

import dictate as d
import zbaudio as za


def speech(seconds=1.0, amp=0.2):
    t = np.arange(int(seconds * 16000)) / 16000
    return (amp * np.sin(2 * np.pi * 220 * t)).astype(np.float32)


# ---- config

def test_defaults():
    c = d.load_config()
    assert (c.hotkey, c.language, c.backend, c.output) == ("ctrl_r", "en", "auto", "paste")
    assert c.resolved_model() == "base.en"
    assert c.resolved_groq_model() == "whisper-large-v3-turbo"


def test_precedence_file_env_cli():
    c = d.load_config({"language": "bn", "restore-delay-ms": 500, "trailing_space": "no"},
                      {"ZB_DICTATE_LANGUAGE": "en", "ZB_DICTATE_HOTKEY": "right alt"},
                      {"hotkey": "F9", "backend": None})
    assert c.language == "en" and c.hotkey == "f9" and c.backend == "auto"
    assert c.restore_delay_ms == 500 and c.trailing_space is False


def test_bangla_defaults():
    c = d.load_config(cli={"language": "bn"})
    assert c.resolved_model() == "small"
    assert c.resolved_groq_model() == "whisper-large-v3"


@pytest.mark.parametrize("name,want", [("Right Ctrl", "ctrl_r"), ("rctrl", "ctrl_r"), ("right-alt", "alt_r"),
                                       ("ctrl_r", "ctrl_r"), ("Caps Lock", "caps_lock"), ("F12", "f12"),
                                       ("scroll_lock", "scroll_lock")])
def test_hotkey_names(name, want):
    assert d.normalize_hotkey(name) == want


@pytest.mark.parametrize("bad", [
    {"hotkey": "banana"}, {"language": "fr"}, {"backend": "openai"}, {"output": "shout"},
    {"model": "huge"}, {"language": "bn", "model": "base.en"}, {"language": "bn", "backend": "moonshine"},
    {"restore_delay_ms": 9999}, {"groq_url": "http://example.com"}, {"max_seconds": 0},
])
def test_bad_settings(bad):
    with pytest.raises(ValueError):
        d.load_config(cli=bad)


def test_unknown_and_secret_keys_rejected_in_file():
    with pytest.raises(ValueError, match="unknown setting"):
        d.load_config({"volume": 3})
    with pytest.raises(ValueError):
        d.load_config({"groq_api_key": "x"})  # keys belong in .env, not dictate.toml
    with pytest.raises(ValueError):
        d.load_config({"fallback": "maybe"})


def test_api_key_from_env_and_hidden_in_repr():
    c = d.load_config(env={"GROQ_API_KEY": "test-key-123"})
    assert c.groq_api_key == "test-key-123"
    assert "test-key-123" not in repr(c)


def test_read_dotenv(tmp_path):
    p = tmp_path / ".env"
    p.write_text("# comment\n\nexport GROQ_API_KEY='abc'\nZB_DICTATE_LANGUAGE = \"bn\"\nBROKEN\n", encoding="utf-8")
    assert d.read_dotenv(str(p)) == {"GROQ_API_KEY": "abc", "ZB_DICTATE_LANGUAGE": "bn"}
    assert d.read_dotenv(str(tmp_path / "missing")) == {}


def test_config_from_cli_files(tmp_path):
    (tmp_path / "dictate.toml").write_text('hotkey = "right alt"\nlanguage = "bn"\n', encoding="utf-8")
    (tmp_path / ".env").write_text("GROQ_API_KEY=from-dotenv\n", encoding="utf-8")
    a = d.parse_cli(["--config", str(tmp_path / "dictate.toml"), "--env-file", str(tmp_path / ".env"),
                     "--backend", "groq"])
    c = d.config_from_cli(a, environ={})
    assert (c.hotkey, c.language, c.backend, c.groq_api_key) == ("alt_r", "bn", "groq", "from-dotenv")
    c2 = d.config_from_cli(a, environ={"GROQ_API_KEY": "from-env"})
    assert c2.groq_api_key == "from-env"


def test_example_toml_is_valid():
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    c = d.load_config(d.read_toml(os.path.join(here, "dictate.example.toml")))
    assert c.hotkey == "ctrl_r"


# ---- Groq request and response

def parse_multipart(headers, body):
    boundary = headers["Content-Type"].split("boundary=")[1].encode()
    parts = {}
    for chunk in body.split(b"--" + boundary)[1:-1]:
        head, _, value = chunk.strip(b"\r\n").partition(b"\r\n\r\n")
        name = head.split(b'name="')[1].split(b'"')[0].decode()
        parts[name] = value
    assert body.endswith(b"--" + boundary + b"--\r\n")
    return parts


def test_build_groq_request():
    url, headers, body = d.build_groq_request(b"RIFFfake", "whisper-large-v3-turbo", "en", "k-1", boundary="BB")
    assert url == "https://api.groq.com/openai/v1/audio/transcriptions"
    assert headers["Authorization"] == "Bearer k-1"
    assert headers["Content-Type"] == "multipart/form-data; boundary=BB"
    parts = parse_multipart(headers, body)
    assert parts["model"] == b"whisper-large-v3-turbo" and parts["language"] == b"en"
    assert parts["response_format"] == b"json" and parts["temperature"] == b"0"
    assert parts["file"] == b"RIFFfake"
    assert b'filename="speech.wav"' in body and b"Content-Type: audio/wav" in body


def test_build_groq_request_needs_key():
    with pytest.raises(d.TranscribeError):
        d.build_groq_request(b"x", "m", "en", "")


def test_parse_groq_response():
    assert d.parse_groq_response(200, b'{"text": " Hello there. ", "x_groq": {"id": "r"}}') == "Hello there."
    with pytest.raises(d.TranscribeError, match="401: Invalid API Key"):
        d.parse_groq_response(401, b'{"error": {"message": "Invalid API Key", "type": "invalid_request_error"}}')
    with pytest.raises(d.TranscribeError, match="HTTP 502"):
        d.parse_groq_response(502, b"<html>bad gateway</html>")
    with pytest.raises(d.TranscribeError, match="without a text"):
        d.parse_groq_response(200, b'{"segments": []}')


def test_groq_backend_with_mock_http():
    seen = {}

    def http(url, headers, body, timeout):
        seen.update(url=url, headers=headers, body=body, timeout=timeout)
        return 200, json.dumps({"text": "আমি আসছি"}).encode()
    cfg = d.load_config(env={"GROQ_API_KEY": "k"}, cli={"language": "bn"})
    b = d.make_backend("groq", cfg, http=http)
    assert b.transcribe(speech(0.5), "bn") == "আমি আসছি"
    parts = parse_multipart(seen["headers"], seen["body"])
    assert parts["model"] == b"whisper-large-v3" and parts["language"] == b"bn"
    with wave.open(io.BytesIO(parts["file"])) as w:
        assert (w.getframerate(), w.getnchannels(), w.getnframes()) == (16000, 1, 8000)
    assert seen["timeout"] == 30.0


# ---- backend selection and fallback

ALL = lambda name: True  # noqa: E731
NONE = lambda name: False  # noqa: E731


def names(bs):
    return [b.name for b in bs]


def test_auto_english_order():
    cfg = d.load_config(env={"GROQ_API_KEY": "k"})
    chosen, skipped = d.select_backends(cfg, has_module=ALL)
    assert names(chosen) == ["moonshine", "faster-whisper", "groq"] and skipped == {}


def test_auto_english_only_groq():
    cfg = d.load_config(env={"GROQ_API_KEY": "k"})
    chosen, skipped = d.select_backends(cfg, has_module=NONE)
    assert names(chosen) == ["groq"]
    assert set(skipped) == {"moonshine", "faster-whisper"}


def test_auto_bangla_never_moonshine():
    cfg = d.load_config(env={"GROQ_API_KEY": "k"}, cli={"language": "bn"})
    chosen, _ = d.select_backends(cfg, has_module=ALL)
    assert names(chosen) == ["groq", "faster-whisper"]


def test_explicit_backend_with_and_without_fallback():
    cfg = d.load_config(env={"GROQ_API_KEY": "k"}, cli={"backend": "groq"})
    assert names(d.select_backends(cfg, has_module=ALL)[0]) == ["groq", "moonshine", "faster-whisper"]
    cfg = d.load_config({"fallback": False}, {"GROQ_API_KEY": "k"}, {"backend": "groq"})
    assert names(d.select_backends(cfg, has_module=ALL)[0]) == ["groq"]


def test_nothing_ready():
    chosen, skipped = d.select_backends(d.load_config(), has_module=NONE)
    assert chosen == []
    assert skipped["groq"] == "GROQ_API_KEY not set"
    assert "not installed" in skipped["faster-whisper"]


class FakeBackend:
    def __init__(self, name, text=None, error=None):
        self.name, self.text, self.error, self.calls = name, text, error, 0

    def ready(self):
        return True, "fake"

    def prepare(self):
        pass

    def transcribe(self, audio, language):
        self.calls += 1
        if self.error:
            raise self.error
        return self.text


def test_fallback_to_next_backend():
    a = FakeBackend("moonshine", error=RuntimeError("model missing"))
    b = FakeBackend("groq", text="hello")
    r = d.transcribe_with_fallback([a, b], speech(), "en")
    assert (r.text, r.backend) == ("hello", "groq")
    assert r.errors == ["moonshine: model missing"]


def test_all_fail():
    with pytest.raises(d.TranscribeError, match="all transcribers failed"):
        d.transcribe_with_fallback([FakeBackend("groq", error=d.TranscribeError("HTTP 500"))], speech(), "en")
    with pytest.raises(d.TranscribeError, match="no transcriber"):
        d.transcribe_with_fallback([], speech(), "en")


def test_faster_whisper_backend_with_fake_model():
    class Seg:
        def __init__(self, t):
            self.text = t

    class Model:
        def transcribe(self, audio, **kw):
            self.kw = kw
            assert audio.dtype == np.float32
            return iter([Seg(" Hello"), Seg(" world.")]), None
    b = d.FasterWhisperBackend("base.en", has_module=ALL)
    b._model = Model()
    assert b.transcribe(speech(), "en") == "Hello world."
    assert b._model.kw["language"] == "en" and b._model.kw["beam_size"] == 1


def test_moonshine_backend_with_fake_module():
    seen = {}

    class Mod:
        @staticmethod
        def transcribe(path, model):
            with wave.open(path) as w:
                seen.update(rate=w.getframerate(), frames=w.getnframes(), model=model, path=path)
            return ["Testing one two."]
    b = d.MoonshineBackend("moonshine/base", has_module=ALL)
    b._mod = Mod
    assert b.transcribe(speech(0.25), "en") == "Testing one two."
    assert seen["rate"] == 16000 and seen["frames"] == 4000 and seen["model"] == "moonshine/base"
    assert not os.path.exists(seen["path"])  # temp file removed
    with pytest.raises(d.TranscribeError):
        b.transcribe(speech(), "bn")


# ---- clipboard and typing

class FakeClipboard:
    def __init__(self, content="old text", log=None, fail_set=False):
        self.content, self.log, self.fail_set = content, log if log is not None else [], fail_set
        self.on_paste = None

    def get(self):
        self.log.append(("get",))
        return self.content

    def set(self, text):
        if self.fail_set:
            raise RuntimeError("clipboard locked")
        self.log.append(("set", text))
        self.content = text


class FakeKeys:
    def __init__(self, log, clipboard=None, user_copies=None):
        self.log, self.clipboard, self.user_copies = log, clipboard, user_copies

    def paste(self):
        self.log.append(("paste",))
        if self.user_copies is not None:
            self.clipboard.content = self.user_copies

    def type(self, text):
        self.log.append(("type", text))


def run_output(clip_kw=None, keys_kw=None, **kw):
    log = []
    clip = FakeClipboard(log=log, **(clip_kw or {}))
    keys = FakeKeys(log, clip, **(keys_kw or {}))
    how = d.output_text("new words ", clip, keys, sleep=lambda s: log.append(("sleep", s)), **kw)
    return how, log, clip


def test_paste_restores_in_order():
    how, log, clip = run_output(restore_delay_s=0.3)
    assert how == "pasted+restored"
    assert log == [("get",), ("set", "new words "), ("sleep", 0.03), ("paste",), ("sleep", 0.3),
                   ("get",), ("set", "old text")]
    assert clip.content == "old text"


def test_no_restore_if_user_copied_something_new():
    how, log, clip = run_output(keys_kw={"user_copies": "copied meanwhile"})
    assert how == "pasted" and clip.content == "copied meanwhile"


def test_no_restore_when_old_clipboard_empty_or_disabled():
    how, log, _ = run_output(clip_kw={"content": ""})
    assert how == "pasted" and log[-1] == ("paste",)
    how, log, _ = run_output(restore=False)
    assert how == "pasted" and log[-1] == ("paste",)


def test_locked_clipboard_falls_back_to_typing():
    how, log, _ = run_output(clip_kw={"fail_set": True})
    assert how == "typed" and log[-1] == ("type", "new words ")


def test_type_mode_and_empty_text():
    how, log, _ = run_output(mode="type")
    assert how == "typed" and log == [("type", "new words ")]
    assert d.output_text("", FakeClipboard(), FakeKeys([])) == "nothing"


def test_clean_text():
    assert d.clean_text("  hello\n  world ", True) == "hello world "
    assert d.clean_text("hi", False) == "hi"
    assert d.clean_text("   ", True) == ""


# ---- hold to talk

def test_push_to_talk_states():
    p = d.PushToTalk("ctrl_r")
    assert p.key_down("a") is None
    assert p.key_down("ctrl_r") == "start"
    assert p.key_down("ctrl_r") is None  # key repeat
    assert p.key_up("a") is None
    assert p.key_up("ctrl_r") == "stop"
    assert p.key_up("ctrl_r") is None


def test_push_to_talk_shortcut_cancels():
    p = d.PushToTalk("ctrl_r")
    p.key_down("ctrl_r")
    assert p.key_down("c") == "cancel"
    assert p.key_down("v") is None
    assert p.key_up("ctrl_r") is None
    assert p.key_down("ctrl_r") == "start"  # next hold works again
    q = d.PushToTalk("ctrl_r", cancel_on_other_key=False)
    q.key_down("ctrl_r")
    assert q.key_down("c") is None and q.key_up("ctrl_r") == "stop"


def test_pynput_key_name():
    class K:
        name = "ctrl_r"

    class C:
        char = "C"

    class V:
        vk = 255
    assert d.pynput_key_name(K()) == "ctrl_r"
    assert d.pynput_key_name(C()) == "c"
    assert d.pynput_key_name(V()) == "vk255"


# ---- the app, end to end with fakes

class FakeMic:
    def __init__(self, audio):
        self.audio, self.started, self.cancelled = audio, 0, 0

    def start(self):
        self.started += 1

    def stop(self):
        return self.audio

    def cancel(self):
        self.cancelled += 1


def make_app(audio, backend):
    log, lines = [], []
    clip = FakeClipboard(log=log)
    ticks = iter(range(0, 10_000, 10))
    app = d.DictationApp(d.load_config(), FakeMic(audio), [backend], clip, FakeKeys(log, clip),
                         out=lines.append, clock=lambda: next(ticks) / 1000.0, sleep=lambda s: None)
    return app, log, lines


def test_app_hold_speak_release_pastes():
    audio = np.concatenate([np.zeros(8000), speech(1.0), np.zeros(8000)]).astype(np.float32)
    b = FakeBackend("groq", text=" Call the surveyor at five. ")
    app, log, lines = make_app(audio, b)
    app.on_key_down("ctrl_r")
    assert app.mic.started == 1 and "listening" in lines[-1]
    app.on_key_up("ctrl_r")
    assert app.busy.is_set()
    job = app.jobs.get_nowait()
    text = app.process(*job)
    assert text == "Call the surveyor at five. "
    assert ("set", "Call the surveyor at five. ") in log and ("paste",) in log
    assert log[-1] == ("set", "old text")
    timing = [l for l in lines if "release to text" in l][0]
    assert "2.0 s audio" in timing and "groq" in timing and "trim" in timing and " ms" in timing
    assert not app.busy.is_set()


def test_app_silence_is_not_sent():
    b = FakeBackend("groq", text="Thank you.")
    app, log, lines = make_app(np.zeros(16000, dtype=np.float32), b)
    assert app.process(np.zeros(16000, dtype=np.float32), 0.0) is None
    assert b.calls == 0 and "no speech" in lines[-1] and log == []


def test_app_shortcut_cancels_and_busy_blocks():
    app, log, lines = make_app(speech(), FakeBackend("groq", text="x"))
    app.on_key_down("ctrl_r")
    app.on_key_down("c")
    assert app.mic.cancelled == 1
    app.on_key_up("ctrl_r")
    assert app.jobs.empty()
    app.busy.set()
    app.on_key_down("ctrl_r")
    assert app.mic.started == 1 and "still working" in lines[-1]


def test_app_reports_transcriber_failure():
    app, log, lines = make_app(speech(), FakeBackend("groq", error=RuntimeError("offline")))
    assert app.process(speech(), 0.0) is None
    assert "all transcribers failed" in lines[-1] and ("paste",) not in log
    assert not app.busy.is_set()


def test_check_mode(tmp_path, capsys, monkeypatch):
    monkeypatch.setattr(d, "module_installed", lambda name: False)
    monkeypatch.setenv("GROQ_API_KEY", "k")
    code = d.main(["--check", "--config", str(tmp_path / "none.toml"), "--env-file", str(tmp_path / "none")])
    out = capsys.readouterr().out
    assert code == 0 and "ready:   groq" in out and "skipped: faster-whisper" in out


def test_no_ready_backend_exits(tmp_path, capsys, monkeypatch):
    monkeypatch.setattr(d, "module_installed", lambda name: False)
    monkeypatch.delenv("GROQ_API_KEY", raising=False)
    assert d.main(["--config", str(tmp_path / "x"), "--env-file", str(tmp_path / "y")]) == 2
    assert "No transcriber is ready" in capsys.readouterr().out


def test_no_device_libraries_imported():
    for mod in ("soundcard", "pynput", "keyboard", "pyperclip", "faster_whisper", "moonshine_onnx"):
        assert mod not in sys.modules
