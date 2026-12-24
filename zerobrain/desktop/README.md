# ZeroBrain desktop tools (Windows)

Two small programs that run on Windows itself, not in WSL (WSL cannot hear Windows' audio):

| Program | Replaces | What it does |
|---|---|---|
| `recorder.py` | Granola's recording | Records your microphone and what the laptop plays (the other people on a call) as two files, for ZeroBrain to turn into notes |
| `dictate.py` | Wispr Flow | Hold Right Ctrl, speak, let go: the words are pasted where your cursor is |

Both are free. Nothing is sent to a rented server, except dictation audio when you choose Groq.

## Install (once)

1. Install Python 3.12 from python.org (Windows installer, 64-bit). On the first screen tick
   **Add python.exe to PATH**.
2. Open **PowerShell** and go to this folder. If the repo is in WSL, that is something like:
   ```
   cd \\wsl$\Ubuntu\home\<your WSL user>\zerobrain\desktop
   ```
   (Copying the `desktop` folder to `C:\ZeroBrain\desktop` also works, and runs faster.)
3. Install what each program needs:
   ```
   python -m pip install -r requirements-recorder.txt
   python -m pip install -r requirements-dictate.txt
   ```

## Meeting recorder

**Say you are recording.** Before you start, tell everyone on the call, or paste this in the call chat:
"Quick note: I'm recording this call so I can take accurate notes. The recording stays on my own laptop.
Tell me if you'd rather I didn't." If anyone objects, don't record. The recorder never starts by itself.

```
python recorder.py start "Call with REHAB"
```

- A line shows a level bar for **me** (your mic) and **them** (the laptop's sound). Both should move when
  people talk. **them** says "no data" while the laptop plays nothing; that is normal.
- Press **Ctrl+C** to stop. It also stops by itself after 3 hours (`--max-minutes 90` to change, `0` for none).
- In-person meeting with no call: `python recorder.py start "Site visit" --mic-only`
- See your devices: `python recorder.py devices`. It always records the Windows **default** mic and
  speaker, so pick those in Windows sound settings.
- Use headphones on calls, or your mic also picks up the other side.

**Where recordings go:** `C:\Users\<you>\ZeroBrain\recordings\` (change with `--dir D:\somewhere`, or set
`ZB_RECORDINGS_DIR`). Each meeting makes three files:

```
20261219-153012-me.wav     your microphone, 16 kHz mono
20261219-153012-them.wav   the laptop's sound, 16 kHz mono
20261219-153012.json       {"title", "start", "end", ...}; "end" is null while still recording
```

Audio is saved every second, so if the laptop crashes you lose at most about a second.

**For the ZeroBrain daemon** (in WSL), add this line to its `.env`, with your Windows user name:

```
MEETINGS_DIR=/mnt/c/Users/<your Windows user name>/ZeroBrain/recordings
```

The daemon should only pick up a meeting once its `.json` has an `end` time.

## Dictation

```
python dictate.py
```

Hold **Right Ctrl**, speak, let go. The text is pasted into the window you are typing in, and your old
clipboard text is put back. Right Ctrl plus another key (a shortcut like Right Ctrl + C) cancels.
Each time it prints how long each step took (trim, transcribe, paste).

Settings: copy `dictate.example.toml` to `dictate.toml` and edit it, or use flags:

```
python dictate.py --lang bn                 # Bangla
python dictate.py --hotkey "right alt"
python dictate.py --backend groq
python dictate.py --output type             # for apps that block paste
python dictate.py --check                   # show settings and which transcribers are ready
```

**Transcribers** (`backend = "auto"` picks the first one that is ready):

- English: Moonshine (if you installed it) → local faster-whisper (`base.en`) → Groq.
- Bangla: Groq (`whisper-large-v3`) → local faster-whisper (`small`). Stock Whisper is weak at Bangla,
  so expect mistakes either way; the local one is also slow.
- The first run of faster-whisper downloads the model (base.en about 150 MB, small about 500 MB).

**Groq** (free key from console.groq.com): make a file called `.env` in this folder with one line:

```
GROQ_API_KEY=your-key-here
```

With Groq your speech is sent to Groq's servers to be transcribed. Without a key, everything stays on
the laptop. `.env` and `dictate.toml` are ignored by git, so the key is not committed.

Limits: Windows does not let a normal program paste into apps running as administrator. Only text on the
clipboard is restored; an image you had copied is replaced.

## What was tested, and a 5-minute check for you

The logic was tested on Linux with 99 automated tests (`cd desktop && python3 -m pytest -q`): saving
audio in chunks and surviving a crash, file names, the `.json` file, converting 48 kHz stereo to 16 kHz
mono, the level bar, cutting silence, keeping both tracks aligned when the laptop is silent, building
and reading Groq requests (with a fake server), choosing and falling back between transcribers,
the clipboard restore order, the hotkey hold/cancel logic and the settings.

**The parts that touch Windows could only be tested on Windows:** recording from the real mic and
the laptop's sound, the hotkey, the clipboard, pasting, and loading the real Whisper or Moonshine models.
Please check them once:

1. `python recorder.py devices`: your mic and speakers are listed. (1 min)
2. Play a YouTube video and run `python recorder.py start "test"`. Talk too. Both bars move. Ctrl+C
   after 20 seconds. (1 min)
3. Open the two `.wav` files in the recordings folder: `-me` has your voice, `-them` has the video,
   and both are about 20 seconds long. (1 min)
4. `python dictate.py --check`, then `python dictate.py`. Copy any word first. Click in Notepad,
   hold Right Ctrl, say "testing one two three", let go. The text appears, and Ctrl+V afterwards
   still pastes the word you had copied. (2 min)
5. If anything fails, send the error text to ZeroBrain on Telegram.
