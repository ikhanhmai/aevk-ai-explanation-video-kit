# Publishing scripts

Two small Python scripts that take a finished film or picture to a channel. They are optional: nothing else in this
repository uses them, and they are not part of the crates.

| Script | Does | Needs |
|---|---|---|
| `youtube_upload.py` | Uploads one video with the official YouTube Data API v3, now or at a set time | Python 3.11, the packages in `requirements.txt`, your own Google Cloud project |
| `instagram_post.py` | Connects an Instagram account and posts one image through [Zernio](https://docs.zernio.com/quickstart.mdx), a paid service | Python 3.11, a Zernio key |

Both send nothing until you ask: `youtube_upload.py` has `--dry-run` and uploads as private by default, and
`instagram_post.py post` only prints the request unless you add `--publish`.

## Keep your keys out of the repository

- No key belongs in a script, a scene, a commit, an issue or a screenshot.
- `youtube_upload.py` reads `client_secret.json` and writes `youtube_token.json` in `~/.config/aevk`, or in the folder
  that `AEVK_CREDENTIALS_DIR` names. The token file is readable by you only. Whoever has it can upload to your channel.
- `instagram_post.py` reads `ZERNIO_API_KEY` from the environment. Set it without leaving it in your shell's history:
  `read -rs ZERNIO_API_KEY && export ZERNIO_API_KEY`
- This repository's `.gitignore` leaves out `.env`, `client_secret*.json` and `*token.json`, as a second line of defence.
- A key that was committed or pasted somewhere public is lost, also after you delete it. Revoke it and make a new one: Google
  Cloud console, Credentials, and [your Google account's connections](https://myaccount.google.com/connections); or your
  Zernio account.

## YouTube

Once:

1. In the [Google Cloud console](https://console.cloud.google.com), create a project and enable **YouTube Data API v3**.
2. Set up the OAuth consent screen as External, and add the Google account of your channel as a test user.
3. Create an OAuth client ID of the type **Desktop app** and download its JSON file.
4. Save it as `~/.config/aevk/client_secret.json`.
5. `python3 -m pip install -r tools/publish/requirements.txt`, best in a virtual environment.

Then look at the request, and upload:

```sh
python3 tools/publish/youtube_upload.py --file film.mp4 --title "How a hydraulic press works" --dry-run
python3 tools/publish/youtube_upload.py --file film.mp4 --title "How a hydraulic press works"
```

The first upload opens a browser to sign in. Good to know:

- While Google has not audited your Cloud project, YouTube keeps videos uploaded through it private.
- While the consent screen is in Testing, the sign-in ends after 7 days.
- Uploads count against the daily quota of your Cloud project.

## Instagram

The account must be a Business or Creator account.

```sh
python3 tools/publish/instagram_post.py connect --username your_account
python3 tools/publish/instagram_post.py status CONNECTION_ID
python3 tools/publish/instagram_post.py post --account ACCOUNT_ID --image https://example.com/still.png --caption "..."
```

The last command prints the request. Add `--publish` to post it. `--ai-content` adds Instagram's AI label.

## Tests

`python3 -m unittest discover tools/publish` runs offline and needs no key. The tests do not call YouTube or Zernio.
