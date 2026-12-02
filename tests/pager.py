"""Drive mdui through a real pseudoterminal on macOS and Linux."""

import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
import time
import unittest
import zlib


BINARY = str(Path(sys.argv.pop(1)).resolve())


class Pager:
    def __init__(self, root, state, *args, editor=None):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            try:
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 22, 100, 0, 0))
                os.environ.update(TERM="xterm-256color", XDG_STATE_HOME=str(state))
                os.environ.pop("NO_COLOR", None)
                if editor is not None:
                    os.environ["VISUAL"] = editor
                os.chdir(root)
                os.execv(BINARY, [BINARY, *args])
            finally:
                os._exit(127)
        self.pending = b""

    def __enter__(self):
        return self

    def __exit__(self, *_):
        os.close(self.fd)
        if self.pid is not None and os.waitpid(self.pid, os.WNOHANG)[0] == 0:
            try:
                os.kill(self.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            os.waitpid(self.pid, 0)

    def expect(self, text):
        needle = text.encode()
        deadline = time.monotonic() + 8
        while needle not in self.pending:
            if time.monotonic() > deadline:
                raise AssertionError(f"Missing {text!r} in {self.pending[-1500:]!r}")
            if select.select([self.fd], [], [], 0.1)[0]:
                self.pending += os.read(self.fd, 65536)
        _, _, self.pending = self.pending.partition(needle)

    def send(self, text):
        self.pending = b""
        os.write(self.fd, text.encode())

    def quit(self):
        self.send("q")
        self.expect("\x1b[?1049l")
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.pid = None
                if status != 0:
                    raise AssertionError(f"mdui exited with {status}")
                return
            time.sleep(0.01)
        raise AssertionError("mdui did not exit")


def png_pixel(path):
    def chunk(name, data):
        return (
            struct.pack(">I", len(data))
            + name
            + data
            + struct.pack(">I", zlib.crc32(name + data))
        )

    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(b"\x00\xff\x00\x00"))
        + chunk(b"IEND", b"")
    )


class PagerTests(unittest.TestCase):
    def test_workspace_navigation_search_bookmarks_live_reload_and_preview(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state = root / ".state"
            home = root / "home.md"
            home.write_text("# Home\n\n[[target#Finish]]\n\n![Red](sample.png)\n")
            target = root / "target.md"
            target.write_text("# Start\n\n" + "\n\n".join(["Filler"] * 25) + "\n\n## Finish\n\nThe needle is here.\n")
            png_pixel(root / "sample.png")
            with Pager(root, state, ".") as pager:
                pager.expect("Files")
                pager.send("hme\r")
                pager.expect("home.md")
                pager.send("l")
                pager.expect("target#Finish")
                pager.send("\r")
                pager.expect("needle")
                pager.send("o")
                pager.expect("Outline")
                pager.expect("Finish")
                pager.send("\x1b")
                pager.expect("target.md")
                pager.send("v")
                pager.expect("Workspace link graph")
                pager.expect("target.md")
                pager.send("\x1b")
                pager.expect("target.md")
                pager.send("/needle\r")
                pager.expect("\x1b[7mneedle")
                pager.send("m")
                pager.expect("Bookmark added")
                pager.send("M")
                pager.expect("Bookmarks")
                pager.send("\x1b")
                pager.expect("target.md")
                pager.send("H")
                pager.expect("home.md")
                pager.send("l")
                pager.expect("sample.png")
                pager.send("sample\r")
                pager.expect("Esc close preview")
                pager.send("\x1b")
                pager.expect("home.md")
                home.write_text(home.read_text() + "\nChanged externally\n")
                pager.expect("Changed")
                pager.send("sneedle\r")
                pager.expect("Workspace matches")
                pager.expect("The needle is here.")
                pager.send("\r")
                pager.expect("\x1b[7mneedle")
                pager.quit()
            with Pager(root, state, "target.md") as pager:
                pager.expect("needle")
                pager.send("M")
                pager.expect("Bookmarks")
                pager.send("\x1b")
                pager.expect("target.md")
                pager.quit()

    def test_editor_arguments_and_automatic_reload(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            note = root / "note.md"
            note.write_text("# Editor integration\n")
            editor = root / "change-note.sh"
            editor.write_text(
                "#!/bin/sh\n"
                "[ \"$1\" = flag ] || exit 1\n"
                "printf '\\nRevised\\n' >> \"$2\"\n"
            )
            with Pager(root, root / ".state", "note.md", editor="sh change-note.sh flag") as pager:
                pager.expect("integration")
                pager.send("e")
                pager.expect("Revised")
                pager.quit()
            self.assertIn("Revised", note.read_text())


if __name__ == "__main__":
    unittest.main()
