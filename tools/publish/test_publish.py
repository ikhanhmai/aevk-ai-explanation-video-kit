"""Offline tests of the publishing scripts: python3 -m unittest discover tools/publish"""
import contextlib
import io
import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import instagram_post
import youtube_upload

SECRET = "not-a-real-key-8c1f"


def run(module, *args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        module.main(list(args))
    return out.getvalue(), err.getvalue()


class YouTube(unittest.TestCase):
    def dry(self, *more):
        return json.loads(run(youtube_upload, "--file", __file__, "--title", "T", "--dry-run", *more)[0])

    def test_an_upload_is_private_unless_asked(self):
        self.assertEqual(self.dry()["status"]["privacyStatus"], "private")

    def test_a_scheduled_upload_is_private_and_in_utc(self):
        status = self.dry("--privacy", "public", "--publish-at", "2027-01-20T19:00+07:00")["status"]
        self.assertEqual((status["privacyStatus"], status["publishAt"]), ("private", "2027-01-20T12:00:00Z"))

    def test_a_title_that_is_too_long_is_refused(self):
        with self.assertRaises(SystemExit):
            run(youtube_upload, "--file", __file__, "--title", "x" * 101, "--dry-run")

    @unittest.skipIf(os.name == "nt", "file modes")
    def test_the_sign_in_is_readable_by_its_owner_only(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "new" / "token.json"
            youtube_upload.write_private(path, "{}")
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)


class Instagram(unittest.TestCase):
    POST = "post", "--account", "a", "--image", "https://example.com/a.png", "--caption", "c"

    def test_a_post_is_only_printed_without_publish(self):
        with mock.patch.object(instagram_post, "call", side_effect=AssertionError("sent")):
            self.assertEqual(json.loads(run(instagram_post, *self.POST)[0])["content"], "c")

    def test_the_same_post_has_the_same_key(self):
        with mock.patch.object(instagram_post, "call", return_value={}) as call:
            run(instagram_post, *self.POST, "--publish")
            run(instagram_post, *self.POST, "--publish")
        self.assertEqual(call.call_args_list[0], call.call_args_list[1])

    def test_the_key_goes_into_the_header_and_not_into_the_output(self):
        with mock.patch.dict(os.environ, ZERNIO_API_KEY=SECRET), \
                mock.patch("urllib.request.urlopen", return_value=io.BytesIO(b'{"status": "ok"}')) as sent:
            out, err = run(instagram_post, "show", "p1")
        self.assertEqual(sent.call_args.args[0].get_header("Authorization"), f"Bearer {SECRET}")
        self.assertNotIn(SECRET, out + err)

    def test_no_key_is_a_clear_error(self):
        with mock.patch.dict(os.environ, ZERNIO_API_KEY=""), self.assertRaisesRegex(SystemExit, "ZERNIO_API_KEY"):
            instagram_post.main(["show", "p1"])


if __name__ == "__main__":
    unittest.main()
