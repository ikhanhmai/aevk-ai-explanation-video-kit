#!/usr/bin/env python3
"""Connect an Instagram account and post an image through the Zernio API v2. Standard library only.

  python3 instagram_post.py connect --username your_account   # prints a link to approve in a browser
  python3 instagram_post.py status CONNECTION_ID              # prints the account id once approved
  python3 instagram_post.py post --account ACCOUNT_ID --image https://... --caption "..."             # preview
  python3 instagram_post.py post --account ACCOUNT_ID --image https://... --caption "..." --publish   # posts
  python3 instagram_post.py show POST_ID                      # state and link of a post

The key is read from the environment variable ZERNIO_API_KEY and is never printed or written.
"""
import argparse
import hashlib
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request

API = "https://api.zernio.com/v2"
CAPTION_MAX = 2200


def call(method, path, body=None, idempotency_key=None):
    key = os.environ.get("ZERNIO_API_KEY", "").strip()
    if not key:
        sys.exit("ZERNIO_API_KEY is not set: see tools/publish/README.md, Instagram")
    headers = {"Authorization": f"Bearer {key}", "Accept": "application/json", "User-Agent": "aevk-publish/0.1"}
    data = None
    if body is not None:
        data, headers["Content-Type"] = json.dumps(body).encode(), "application/json"
    if idempotency_key:
        headers["Idempotency-Key"] = idempotency_key
    try:
        with urllib.request.urlopen(urllib.request.Request(API + path, data, headers, method=method), timeout=60) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        sys.exit(f"Zernio answered {e.code}: {e.read().decode(errors='replace')[:300]}")
    except urllib.error.URLError as e:
        sys.exit(f"Zernio cannot be reached: {e.reason}")


def show_json(value):
    print(json.dumps(value, ensure_ascii=False, indent=2))


def connect(args):
    # A new sign-in for exactly this account, so that another one open in the browser is not connected by mistake.
    answer = call("POST", "/connections", {"platform": "instagram", "forceReauth": True,
                                           "expectedUsername": args.username.lstrip("@")})
    print(f"connection id: {answer['id']}\nopen this link to approve it:\n{answer['authUrl']}")


def status(args):
    answer = call("GET", "/connections/" + urllib.parse.quote(args.id, safe=""))
    show_json({k: answer.get(k) for k in ("status", "accountIds", "error")})


def post_body(args):
    if len(args.caption) > CAPTION_MAX:
        sys.exit(f"the caption has {len(args.caption)} characters; Instagram takes {CAPTION_MAX}")
    if not args.image.startswith("https://"):
        sys.exit("--image must be a public https address of a JPEG or PNG file")
    target = {"platform": "instagram", "accountId": args.account}
    if args.ai_content:
        target["platformOptions"] = {"isAiGenerated": True}
    return {"content": args.caption, "mediaItems": [{"type": "image", "url": args.image}],
            "platforms": [target], "publishNow": True}


def post(args):
    body = post_body(args)
    if not args.publish:
        show_json(body)
        print("nothing was posted: add --publish to post it", file=sys.stderr)
        return
    # The same post has the same key, so running the command again does not post it twice.
    show_json(call("POST", "/posts", body, hashlib.sha256(json.dumps(body, sort_keys=True).encode()).hexdigest()))


def show(args):
    answer = call("GET", "/posts/" + urllib.parse.quote(args.id, safe=""))
    show_json({"status": answer.get("status"),
               "platforms": [{k: t.get(k) for k in ("status", "platformPostUrl", "error")} for t in answer.get("platforms", [])]})


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(required=True)
    c = sub.add_parser("connect")
    c.add_argument("--username", required=True)
    c.set_defaults(run=connect)
    for name, run in (("status", status), ("show", show)):
        c = sub.add_parser(name)
        c.add_argument("id")
        c.set_defaults(run=run)
    c = sub.add_parser("post")
    c.add_argument("--account", required=True)
    c.add_argument("--image", required=True)
    c.add_argument("--caption", required=True)
    c.add_argument("--ai-content", action="store_true", help="add Instagram's AI label; it cannot be changed later")
    c.add_argument("--publish", action="store_true", help="really post; without it the request is only printed")
    c.set_defaults(run=post)
    args = p.parse_args(argv)
    args.run(args)


if __name__ == "__main__":
    main()
