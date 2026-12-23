# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""scripts/libmpv_sources.py: what a broken download leaves behind and what the lock declares."""
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import libmpv_sources  # noqa: E402


class Response(io.BytesIO):
    """A server that promises `length` bytes; `breaks` raises after what it has."""

    def __init__(self, body: bytes, length: int, breaks: bool):
        super().__init__(body)
        self.headers = {"Content-Length": str(length)}
        self.breaks = breaks

    def read(self, *size):
        data = super().read(*size)
        if not data and self.breaks:
            raise ConnectionResetError("cut")
        return data


class Download(unittest.TestCase):
    def fetch(self, response: Response) -> list[str]:
        with tempfile.TemporaryDirectory() as folder:
            with mock.patch("urllib.request.urlopen", return_value=response):
                try:
                    libmpv_sources.download("https://example.invalid/a.7z", Path(folder) / "a.7z")
                except OSError:
                    pass
            return sorted(p.name for p in Path(folder).iterdir())

    def test_a_complete_download_gets_its_name(self):
        self.assertEqual(self.fetch(Response(b"abc", 3, False)), ["a.7z"])

    def test_an_interrupted_or_short_download_leaves_nothing(self):
        self.assertEqual(self.fetch(Response(b"abc", 9, True)), [])
        self.assertEqual(self.fetch(Response(b"abc", 9, False)), [])


class Declarations(unittest.TestCase):
    def test_guessed_commits_are_called_estimates(self):
        components = json.loads(libmpv_sources.LOCK.read_text(encoding="utf-8"))["components"]
        hows = {c["how"] for c in components if "how" in c}
        self.assertIn(libmpv_sources.ESTIMATE, hows)
        self.assertEqual(hows - {libmpv_sources.ESTIMATE}, {"named by the build files", "build log"})
        self.assertTrue(libmpv_sources.RUST <= {c["name"] for c in components})


if __name__ == "__main__":
    unittest.main()
