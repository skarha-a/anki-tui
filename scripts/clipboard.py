"""Desktop clipboard for the editor: formatted text, pictures and copied files.

One JSON object per line. {"cmd": "read"} answers {"html", "text", "files"};
{"cmd": "write", "html", "text"} answers {}. It stays open because the program that copied
has to be running when another one pastes.
"""

import hashlib
import json
import sys
import tempfile
import threading
from pathlib import Path

from PyQt6.QtCore import QBuffer, QMimeData, QObject, pyqtSignal
from PyQt6.QtGui import QGuiApplication


class Lines(QObject):
    line = pyqtSignal(str)
    closed = pyqtSignal()


def read(clipboard) -> dict:
    data = clipboard.mimeData()
    files = [url.toLocalFile() for url in data.urls() if url.isLocalFile()] if data else []
    if data and data.hasImage() and not files:
        buffer = QBuffer()
        buffer.open(QBuffer.OpenModeFlag.WriteOnly)
        clipboard.image().save(buffer, "PNG")
        content = bytes(buffer.data())
        folder = Path(tempfile.mkdtemp(prefix="anki-tui-"))
        path = folder / f"paste-{hashlib.sha1(content).hexdigest()}.png"
        path.write_bytes(content)
        return {"html": "", "text": "", "files": [str(path)], "temporary": True}
    return {
        "html": data.html() if data and data.hasHtml() else "",
        "text": data.text() if data else "",
        "files": files,
    }


def main() -> None:
    app = QGuiApplication(["anki-tui"])
    app.setQuitOnLastWindowClosed(False)
    clipboard = app.clipboard()
    lines = Lines()

    def handle(line: str) -> None:
        request = json.loads(line)
        answer = {}
        if request["cmd"] == "read":
            answer = read(clipboard)
        else:
            data = QMimeData()
            data.setText(request["text"])
            if request.get("html"):
                data.setHtml(request["html"])
            clipboard.setMimeData(data)
        print(json.dumps(answer, ensure_ascii=False), flush=True)

    def feed() -> None:
        for line in sys.stdin:
            lines.line.emit(line)
        lines.closed.emit()

    lines.line.connect(handle)
    lines.closed.connect(app.quit)
    threading.Thread(target=feed, daemon=True).start()
    app.exec()


main()
