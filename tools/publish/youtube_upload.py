#!/usr/bin/env python3
"""Upload a finished film to YouTube with the official YouTube Data API v3.

  python3 youtube_upload.py --file film.mp4 --title "How a lift works" --dry-run
  python3 youtube_upload.py --file film.mp4 --title "How a lift works" --description-file notes.txt
  python3 youtube_upload.py --file film.mp4 --title "..." --publish-at "2027-01-20 19:00"

Uploads are private unless you ask for something else. The first run opens a browser to sign in.
The sign-in is kept in the folder $AEVK_CREDENTIALS_DIR (default ~/.config/aevk), outside any repository.
"""
import argparse
import datetime as dt
import json
import os
import random
import sys
import time
from pathlib import Path

SCOPES = ["https://www.googleapis.com/auth/youtube.upload"]
RETRY_STATUS = {500, 502, 503, 504}
MAX_RETRIES = 8


def credentials_dir():
    return Path(os.environ.get("AEVK_CREDENTIALS_DIR") or Path.home() / ".config" / "aevk")


def write_private(path, text):
    """Writes a file that only its owner can read."""
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as f:
        f.write(text)
    os.chmod(path, 0o600)


def service():
    from google.auth.transport.requests import Request
    from google.oauth2.credentials import Credentials
    from google_auth_oauthlib.flow import InstalledAppFlow
    from googleapiclient.discovery import build

    secret, token = credentials_dir() / "client_secret.json", credentials_dir() / "youtube_token.json"
    creds = Credentials.from_authorized_user_file(str(token), SCOPES) if token.exists() else None
    if not creds or not creds.valid:
        if creds and creds.expired and creds.refresh_token:
            creds.refresh(Request())
        else:
            if not secret.exists():
                sys.exit(f"no {secret}: see tools/publish/README.md, YouTube, steps 1 to 4")
            creds = InstalledAppFlow.from_client_secrets_file(str(secret), SCOPES).run_local_server(port=0, prompt="consent")
        write_private(token, creds.to_json())
    return build("youtube", "v3", credentials=creds)


def rfc3339(value):
    """'2027-01-20 19:00' in this computer's time zone, or an ISO time with its own zone, as UTC."""
    return dt.datetime.fromisoformat(value).astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def body(args):
    description = args.description
    if args.description_file:
        description = Path(args.description_file).read_text(encoding="utf-8")
    if len(args.title) > 100:
        sys.exit(f"the title has {len(args.title)} characters; YouTube takes 100")
    if len(description.encode()) > 5000:
        sys.exit(f"the description has {len(description.encode())} bytes; YouTube takes 5000")
    snippet = {"title": args.title, "description": description, "categoryId": args.category,
               "tags": [t.strip() for t in args.tags.split(",") if t.strip()]}
    if args.language:
        snippet.update(defaultLanguage=args.language, defaultAudioLanguage=args.language)
    status = {"privacyStatus": args.privacy, "selfDeclaredMadeForKids": args.made_for_kids,
              "containsSyntheticMedia": args.ai_content}
    if args.publish_at:  # YouTube schedules only private videos
        status.update(privacyStatus="private", publishAt=rfc3339(args.publish_at))
    return {"snippet": snippet, "status": status}


def send(request):
    """Runs a resumable upload, and waits and goes on after a server or network error."""
    from googleapiclient.errors import HttpError

    response, tries = None, 0
    while response is None:
        try:
            progress, response = request.next_chunk()
            tries = 0
            if progress:
                print(f"  {progress.progress():.0%}", flush=True)
        except (HttpError, OSError) as e:
            if isinstance(e, HttpError) and e.resp.status not in RETRY_STATUS:
                raise
            tries += 1
            if tries > MAX_RETRIES:
                raise
            time.sleep(random.random() * 2 ** tries)
    return response


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--file", required=True)
    p.add_argument("--title", required=True)
    text = p.add_mutually_exclusive_group()
    text.add_argument("--description", default="")
    text.add_argument("--description-file", help="a UTF-8 text file")
    p.add_argument("--tags", default="", help="separated by commas")
    p.add_argument("--privacy", choices=["private", "unlisted", "public"], default="private")
    p.add_argument("--publish-at", help="for example '2027-01-20 19:00', in this computer's time zone")
    p.add_argument("--category", default="27", help="a YouTube category number; 27 is Education")
    p.add_argument("--language", help="for example en or vi")
    p.add_argument("--made-for-kids", action="store_true")
    p.add_argument("--ai-content", action="store_true", help="declare realistic altered or synthetic content")
    p.add_argument("--dry-run", action="store_true", help="print the request and send nothing")
    args = p.parse_args(argv)
    if not Path(args.file).is_file():
        sys.exit(f"no such file: {args.file}")
    request = body(args)
    if args.dry_run:
        print(json.dumps(request, ensure_ascii=False, indent=2))
        return
    from googleapiclient.http import MediaFileUpload

    media = MediaFileUpload(args.file, chunksize=8 * 1024 * 1024, resumable=True)
    video = send(service().videos().insert(part="snippet,status", body=request, media_body=media))
    print(f"https://youtu.be/{video['id']} ({video['status']['privacyStatus']})")


if __name__ == "__main__":
    main()
