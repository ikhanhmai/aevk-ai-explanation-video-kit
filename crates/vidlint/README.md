# vidlint

Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit).

Lint for rendered video files. It answers one question about a finished file:
would a stranger find anything mechanically wrong with it? Black or frozen
picture, a still stretch, audio that is too loud, too quiet, clipped, silent or
shorter than the video, the wrong size, frame rate or pixel format, an MP4
whose index is at the end. The exit code tells a CI job or a coding agent
whether the file passed, and `--json` tells it what to fix and where.

Status: pre-release; formats and flags will change.

## It needs ffmpeg

vidlint does not decode anything itself. It runs the `ffprobe` and `ffmpeg`
you have installed, reads their output, and does all the analysis in Rust.
Both programs must be on `PATH`, or named with `--ffmpeg` and `--ffprobe`, or
with the environment variables `VIDLINT_FFMPEG` and `VIDLINT_FFPROBE`. When
they are missing vidlint exits with code 2 and prints the install command for
your platform.

Developed and used on Linux x86-64 with ffmpeg 6.1.1. On other platforms and
with other ffmpeg versions the only runs are those of the repository's CI
tests.

## Install

From crates.io:

```sh
cargo install --locked vidlint
```

Or from a checkout of this repository:

```sh
cargo install --locked --path crates/vidlint
```

Or build without installing; the binary is then `target/release/vidlint`:

```sh
cargo build --release -p vidlint
```

## Commands

The examples use a six-second test file with three planted faults: half a
second of black picture, a quiet mono tone, and the index at the end.

```sh
ffmpeg -f lavfi -i "testsrc2=s=1080x1920:r=30:d=6,drawbox=w=iw:h=ih:color=black:t=fill:enable='between(t,2,2.5)'" \
       -f lavfi -i "sine=frequency=440:duration=6" \
       -c:v libx264 -pix_fmt yuv420p -c:a aac faulty.mp4
```

The outputs below are from that file, made with ffmpeg 6.1.1 on a machine
with four processor cores. Another ffmpeg version, or another number of cores
(the H.264 encoder splits its work across them), gives another file size and
may change last digits.

### `vidlint check <FILE>`

Checks a file against a profile. `vidlint <FILE>` is the same.

```text
$ vidlint check faulty.mp4
vidlint 0.0.1: faulty.mp4
profile: shorts (built-in), overrides: none

Facts
  file        4687791 bytes
  container   mov,mp4,m4a,3gp,3g2,mj2, 6.000 s, streams: 1 video, 1 audio, 0 other, index after media data
  video       h264 (High), yuv420p, 1080x1920, 30/1 fps, 180 frames, 6.000 s
  audio       aac (LC), 44100 Hz, 1 channel(s) (mono), 6.000 s
  a/v length  audio minus video +0.000 s (declared lengths)
  picture     180 frames decoded (6.000 s) at 160x284, 30/1 fps; activity median 1.447, 10th percentile 1.074
  sound       6.014 s decoded; integrated -21.76 LUFS, range 0.01 LU, true peak -17.68 dBTP, sample peak -17.69 dBFS

Findings
  CODE    LEVEL  TIME           MEASURED          LIMIT             WHAT
  VL0105  error  -              mdat before moov  moov before mdat  the index (moov) is stored after the media data (mdat)
  VL0301  error  2.000-2.533 s  0.533 s           0 s               the picture is black for 0.533 s (16 frame(s))
  VL0412  error  -              -21.76 LUFS       -15 LUFS          integrated loudness -21.76 LUFS is 6.76 LU below the allowed -15.00 LUFS (target -14 within 1 LU)

Fixes
  VL0105  Remux with: ffmpeg -i in.mp4 -c copy -movflags +faststart out.mp4
  VL0301  Look at the render at the reported time; a missing layer or a late first frame is the usual cause.
  VL0412  Raise the gain by the reported difference, for example with ffmpeg's volume or loudnorm filter.

Result: 3 errors, 0 warnings
$ echo $?
1
```

Options:

| Option | Meaning |
|---|---|
| `--profile <NAME\|FILE>` | `shorts` (default), `wide`, or a `.toml` or `.json` profile file |
| `--set <KEY=VALUE>` | Override one threshold; may be repeated |
| `--no-audio` | Allow a file with no audio stream |
| `--mask-band <TOP:BOTTOM>` | Ignore the rows between these fractions of the frame height in the picture checks, for example `0.64:0.76` for a band of burned-in captions |
| `--ffmpeg <PATH>`, `--ffprobe <PATH>` | The tools to run |
| `--timeout <SECONDS>` | Limit for each single ffmpeg or ffprobe run, a whole number of seconds from 1 to 86400; default 600 |
| `--json` | Print the report as JSON |

An option that takes a value may be given only once, except `--set`: a
second `--timeout`, for example, is a usage error and not a silent
replacement of the first.

Times are seconds from the first video frame (picture findings) or the first
audio sample (sound findings). A file whose name starts with `-` goes after
`--`. A file named like a command needs the explicit form, for example
`vidlint check -- facts`.

With `--json` the same run prints one JSON object with the keys `tool`,
`version`, `command`, `file`, `profile` (name, origin, overrides and every
threshold), `facts`, `findings`, `suppressed`, `summary`, `ok` and
`exit_code`, in that order. This is the second finding of the run above, as
printed:

```text
$ vidlint check faulty.mp4 --json
...
    {
      "code": "VL0301",
      "rule": "black-picture",
      "severity": "error",
      "start_s": 2.0,
      "end_s": 2.533,
      "measured": 0.533,
      "threshold": 0.0,
      "unit": "s",
      "message": "the picture is black for 0.533 s (16 frame(s))",
      "fix": "Look at the render at the reported time; a missing layer or a late first frame is the usual cause."
    },
...
  "suppressed": {},
  "summary": {
    "errors": 3,
    "warnings": 0
  },
  "ok": false,
  "exit_code": 1
}
```

`measured` and `threshold` are numbers in the stated `unit`, strings for
things like codec names, or null when the finding has no number. At most 20
findings are listed per rule; the rest are counted in `suppressed` and still
count towards the summary and the exit code. The same file, options and
ffmpeg give the same output bytes on every run.

### `vidlint facts <FILE>`

Prints what was measured without judging it. Useful for choosing thresholds.
`--no-decode` reads the container facts only and skips the picture and sound
lines; `--mask-band` and `--json` work as for `check`. The exit code is 0, or
1 when the file cannot be read as media.

```text
$ vidlint facts faulty.mp4
vidlint 0.0.1: faulty.mp4

Facts
  file        4687791 bytes
  container   mov,mp4,m4a,3gp,3g2,mj2, 6.000 s, streams: 1 video, 1 audio, 0 other, index after media data
  video       h264 (High), yuv420p, 1080x1920, 30/1 fps, 180 frames, 6.000 s
  audio       aac (LC), 44100 Hz, 1 channel(s) (mono), 6.000 s
  a/v length  audio minus video +0.000 s (declared lengths)
  picture     180 frames decoded (6.000 s) at 160x284, 30/1 fps; activity median 1.447, 10th percentile 1.074
  sound       6.014 s decoded; integrated -21.76 LUFS, range 0.01 LU, true peak -17.68 dBTP, sample peak -17.69 dBFS
```

### `vidlint explain [CODE]...`

Describes rules. With no code it lists all of them.

```text
$ vidlint explain VL0301
VL0301 black-picture (default level: error)
  The picture is black for longer than the profile allows.

How it is measured
  The video is decoded to a small grey picture. A frame is black when at least
  black_pixel_ratio of its pixels have a luma at or below black_pixel_level (a
  fraction of full scale). The rule fires for each run of black frames longer
  than black_max_seconds. Rows inside mask_band are ignored.

Profile keys
  black_pixel_level, black_pixel_ratio, black_max_seconds, mask_band,
  severity.VL0301

Fix
  Look at the render at the reported time; a missing layer or a late first
  frame is the usual cause.
```

### `vidlint profile [NAME|FILE]`

Prints every threshold of a profile as commented TOML. The output is itself a
valid profile file, so it is a starting point for a custom one. `--set`,
`--no-audio` and `--mask-band` are applied before printing.

```text
$ vidlint profile wide | head -8
# vidlint profile (built-in)
name = "wide"

# Frame width in pixels.
width = 1920

# Frame height in pixels.
height = 1080
```

### `--help` and `--version`

`vidlint --help` (or `-h`) prints the usage text with every command and
option, and `vidlint --version` (or `-V`) prints the version. Each does
nothing else and exits with code 0, wherever the option stands on the line
before a `--`, and whatever else the line holds. `vidlint help` prints the
same text as `--help`. All three print plain text, also when `--json` is on
the line.

```text
$ vidlint --version
vidlint 0.0.1
```

## JSON output

With `--json`, each of the commands `check`, `facts`, `explain` and `profile`
prints one JSON object on standard output, on success and on failure. Each
object starts with `tool` (always `"vidlint"`), `version` and `command`, and
ends with `ok` and `exit_code`. `command` is the command that ran (`"check"`
also when the word was left out), or `null` when none was recognised. `ok` is
true exactly when the exit code is 0. Between them:

| Command | Keys |
|---|---|
| `check` | `file`, `profile`, `facts`, `findings`, `suppressed`, `summary` |
| `facts` | `file`, `facts` |
| `explain` | `rules`: the rules asked for, or all of them, each with `code`, `name`, `default_severity`, `summary`, `measures`, `keys` and `fix` |
| `profile` | `profile`: its name, origin, overrides and every threshold |

A check that ran and found errors is not a failure of the command: `ok` is
false, `exit_code` is 1, and the findings are there. When a command could not
do its work (exit code 2 or 3), the object has `error` in place of those
keys, and the message is printed on standard error as well:

```text
$ vidlint check missing.mp4 --json
vidlint: cannot read missing.mp4: no such file
{
  "tool": "vidlint",
  "version": "0.0.1",
  "command": "check",
  "error": {
    "kind": "input",
    "message": "cannot read missing.mp4: no such file"
  },
  "ok": false,
  "exit_code": 2
}
$ echo $?
2
```

| Kind | Exit code | Meaning |
|---|---|---|
| `usage` | 2 | Bad or missing arguments. |
| `input` | 2 | The file to check, or a profile file, cannot be read or is not what the command takes. |
| `output` | 2 | The result cannot be written. |
| `environment` | 2 | A tool is missing, does not answer as ffmpeg or ffprobe does, printed something that cannot be understood, or ran past the time limit. |
| `internal` | 3 | A fault in vidlint itself. |

After a usage error, and only then, the last line on standard error points to
the help, for example `Try 'vidlint check --help'.`

In the text reports and in messages, a control character, a line break or an
invisible character inside a file name or any other value is written as
`\u{...}` with its code, for example `\u{000a}` for a line break, so that no
value can start a line of its own. The JSON documents carry the values as
they are, except `error.message`, which is the text of the message.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | The check ran and found nothing at error level |
| 1 | The check ran and found at least one error |
| 2 | Usage or environment problem: bad flag, missing file, ffmpeg absent, invalid profile, time limit passed, output that cannot be written |
| 3 | Internal error |

A file that exists but is empty, cut off or not a video is a finding (exit 1),
not an environment problem. Warnings do not change the exit code.

When standard output cannot be written, for example to a full disk, the exit
code is 2. A reader that closes the pipe early, as in
`vidlint check clip.mp4 | head -3`, is not an error: the exit code is still
the result of the check.

## Checks

Every check has a stable code. `vidlint explain <CODE>` prints the full text.

| Code | Name | Fires when |
|---|---|---|
| VL0101 | unreadable | The file is empty, ffprobe cannot read it as media, or it is a playlist or script that points to other files |
| VL0102 | no-video | There is no video stream (cover art does not count) |
| VL0103 | decode-errors | ffmpeg prints error lines, or fails, while decoding a stream; or the audio has more than 64 channels |
| VL0104 | decode-short | A stream decodes to less time than the container declares, by more than `decode_shortfall_max_seconds` |
| VL0105 | index-at-end | In an MP4 or MOV file the `mdat` box comes before the `moov` box |
| VL0201 | video-codec | The video codec is not in `video_codecs` |
| VL0202 | pixel-format | The pixel format is not in `pixel_formats` |
| VL0203 | frame-size | The stored frame size is not `width` x `height` |
| VL0204 | frame-rate | The nominal frame rate, compared as an exact fraction, is not in `frame_rates` |
| VL0205 | variable-frame-rate | Average and nominal frame rate differ by more than `frame_rate_drift_max` |
| VL0206 | frame-count | The stored frame count differs from duration times frame rate by more than `frame_count_tolerance` |
| VL0301 | black-picture | A run of black frames lasts longer than `black_max_seconds` |
| VL0302 | frozen-picture | The picture stays within `frozen_tolerance` of the first frame of a stretch for longer than `frozen_max_seconds` |
| VL0303 | low-activity | Frames sampled about 0.1 s apart differ by less than `low_activity_threshold` for longer than `low_activity_max_seconds` |
| VL0401 | no-audio | There is no audio stream and `require_audio` is true |
| VL0402 | audio-codec | `audio_codecs` is set and the codec is not in it |
| VL0403 | audio-sample-rate | `audio_sample_rates` is set and the rate is not in it |
| VL0411 | too-loud | Integrated loudness is above target plus tolerance |
| VL0412 | too-quiet | Integrated loudness is below target minus tolerance, or the track is silent |
| VL0413 | true-peak | True peak is above `true_peak_max_dbtp` |
| VL0414 | clipping | A channel has at least `clip_min_samples` neighbouring samples at or above `clip_level` |
| VL0415 | silence | Every channel is below `silence_level_dbfs` for longer than `silence_max_seconds` |
| VL0416 | loudness-unmeasured | Warning: integrated loudness was not judged, because the audio is shorter than the 0.4 s a reading needs or its channel layout is not supported |
| VL0501 | av-length | Audio and video lengths differ by more than `av_diff_max_seconds` |

How the measurements are taken:

- **Container and stream facts** come from `ffprobe -show_format
  -show_streams`. The first video stream that is not an attached picture and
  the first audio stream are checked. The position of the MP4 index is read
  from the file's top-level boxes directly.
- **Picture.** ffmpeg decodes the video once, resampled to the nominal frame
  rate and scaled down to at most 160 pixels wide, 8-bit grey. A frame is black when
  at least 98% of its pixels are at or below 10% of full scale. Frozen and
  low-activity use the mean absolute difference between two frames on a 0 to
  255 scale: frozen compares each frame with the first frame of the current
  stretch, so a slow drift ends the stretch; low-activity compares
  neighbouring samples taken about ten times a second. A black stretch that
  is long enough is also frozen and is reported under both codes.
- **Masked band.** With `--mask-band` or the `mask_band` key, the rows
  between two fractions of the frame height are left out of all three
  picture checks. Burned-in captions change several times a second and hide
  a still scene from a whole-frame measurement; masking their band lets the
  checks see the scene behind them.
- **Sound.** ffmpeg decodes the audio once to 48 kHz float samples with the
  channels as stored: the output is given the stream's own channel layout,
  so nothing is mixed down or remixed. Integrated loudness, loudness range
  and true peak are measured per EBU R 128 by the `ebur128` crate. Silence
  and clipping are plain scans over the samples. Clipped runs less than a
  second apart are reported as one range. Peaks, `clip_min_samples` and the
  sample counts in clipping findings refer to the 48 kHz samples, not to
  the samples of a file stored at another rate.
- **Channel layouts.** Integrated loudness and loudness range are measured
  for mono, stereo, 3.0, quad, 5.0 and 5.1 (with side or back surrounds).
  For any other layout, such as 2.1 or 7.1, the channel weights would be
  wrong, so no loudness is reported and VL0416 says that it was not judged.
  True peak, clipping and silence are measured for every layout.

## Profiles and thresholds

A profile holds every threshold. Two are built in:

- `shorts`: 1080x1920, 30 or 60 frames a second, H.264, yuv420p, audio
  required, integrated loudness -14 LUFS within 1 LU, true peak at most
  -1.5 dBTP, no black frame, no frozen stretch over 1 s, no low-activity
  stretch over 2 s, audio and video lengths within 100 ms, MP4 index at the
  front.
- `wide`: 1920x1080, everything else the same.

The full list of keys and defaults (`vidlint profile shorts`, comments
removed):

```text
width = 1080
height = 1920
frame_rates = ["30/1", "60/1"]
video_codecs = ["h264"]
pixel_formats = ["yuv420p"]
frame_count_tolerance = 0
frame_rate_drift_max = 0.001
require_fast_start = true
decode_shortfall_max_seconds = 0.25
require_audio = true
audio_codecs = []
audio_sample_rates = []
loudness_target_lufs = -14.0
loudness_tolerance_lu = 1.0
true_peak_max_dbtp = -1.5
clip_level = 0.999
clip_min_samples = 3
silence_level_dbfs = -50.0
silence_max_seconds = 2.0
av_diff_max_seconds = 0.1
black_pixel_level = 0.1
black_pixel_ratio = 0.98
black_max_seconds = 0.0
frozen_tolerance = 0.25
frozen_max_seconds = 1.0
low_activity_threshold = 0.15
low_activity_max_seconds = 2.0
```

`mask_band` is not set by default. An empty list allows any value.

Change single keys on the command line with `--set`. Lists are
comma-separated, frame rates are whole numbers or fractions such as
`30000/1001` (decimals like `29.97` are refused because they are not exact),
and any rule can be re-levelled or switched off:

```sh
vidlint check clip.mp4 --profile wide --set frame_rates=24,30000/1001 \
        --set black_max_seconds=0.5 --set severity.VL0105=warning --set severity.VL0303=off
```

Or keep them in a file. Keys that are absent keep the value of the base
profile, which is `shorts` unless `base` says otherwise. JSON files use the
same keys.

```toml
# talk.toml
base = "wide"
name = "talk"
loudness_target_lufs = -16
low_activity_max_seconds = 4
mask_band = [0.64, 0.76]

[severity]
VL0105 = "warning"
```

```sh
vidlint check clip.mp4 --profile talk.toml
```

Every report states the profile, where it came from and the overrides that
were applied. Unknown keys and values out of range are all reported
together, with exit code 2; so is a file that does not parse. A byte order
mark at the start of a profile file is ignored.

### Where the defaults come from

**These are starting values; calibrate them for your material.**
`vidlint facts` prints the numbers to calibrate against.

- **Format** (size, frame rate, H.264, yuv420p, index at the front): the
  delivery format of the video kit this tool is part of.
- **Loudness -14 LUFS within 1 LU**: -14 LUFS is a level widely used as a
  target for online video. Platforms do not publish it as a specification,
  so treat it as a convention.
- **True peak -1.5 dBTP**: EBU R 128 allows at most -1 dBTP; the extra half
  decibel is headroom for lossy audio encoding.
- **Audio and video within 100 ms**: AAC audio is stored in frames of 1024
  samples, about 21 ms at 48 kHz, so the audio of a correct file can be a
  few tens of milliseconds longer than its video. 100 ms leaves room for
  that.
- **Black**: with `black_max_seconds = 0` a single black frame is a finding.
  If your video fades in from black, raise it.
- **Frozen and low-activity**: the 1 s and 2 s limits and the 0.15 activity
  threshold are starting values for fast-paced explainer videos, where
  something on screen changes at all times. They have not been calibrated on
  a broad set of material, and a calm video can trip them.
  `frozen_tolerance = 0.25` has to sit above the noise an encoder adds to a
  held frame, and that noise depends on the encode. Measured on ffmpeg's
  `testsrc2` pattern with one frame held for three seconds: encoded small
  and fast (270x480, x264 `-preset ultrafast`), the hold was reported from
  its first frame at 0.25 with CRF 23, but not at 0.20; with CRF 30 it was
  reported three frames late at 0.25 and from its first frame at 0.40.
  Encoded at 1080x1920 with the default preset, 0.02 was enough at both
  CRF values. One pattern and four encodes; a noisy or grainy source needs
  more.
- **Silence** (-50 dBFS for 2 s) and **clipping** (3 samples at 0.999 of full
  scale) are starting values as well.

## Loudness accuracy

vidlint's loudness numbers were compared with ffmpeg's own `ebur128` filter
(`-af ebur128=peak=true`, ffmpeg 6.1.1) on two test signals. ffmpeg prints one
decimal.

| Signal | Measure | vidlint | ffmpeg | Difference |
|---|---|---|---|---|
| 10 s, 48 kHz stereo: 1 kHz tone left, 440 Hz tone 6 dB lower right | Integrated | -14.21 LUFS | -14.2 LUFS | 0.01 |
| | Loudness range | 0.00 LU | 0.0 LU | 0.00 |
| | True peak | -12.04 dBTP | -12.0 dBFS | 0.04 |
| 16 s, 44.1 kHz stereo pink noise, level stepped by 12 dB every 4 s | Integrated | -23.51 LUFS | -23.5 LUFS | 0.01 |
| | Loudness range | 12.06 LU | 12.1 LU | 0.04 |
| | True peak | -10.62 dBTP | -10.6 dBFS | 0.02 |

The largest difference from ffmpeg's printed value is 0.04. ffmpeg rounds to
one decimal, so this shows agreement to within about 0.1, not better. The
test suite repeats the comparison when ffmpeg is present and fails if
integrated loudness differs by more than 0.1 LU, or range or true peak by
more than 0.3. It makes the same comparison on pink noise in 5.1, 3.0 and
quad (side) layouts.

The audio is resampled to 48 kHz before it is measured, while ffmpeg's
filter measures at the stored rate, so the two can differ more for audio
stored at other rates: stereo pink noise stored at 96 kHz read -25.16 LUFS
here and -24.4 LUFS in ffmpeg, because the part above 24 kHz is gone after
resampling, and the same kind of noise stored at 8 kHz read -27.80 against
-27.5.

A mono file is measured as one channel, as ffmpeg does by default; the same
signal in both channels of a stereo file reads 3 LU higher.

## What it does not check

- **Content.** Whether the picture shows the right thing, whether facts are
  true, whether the narration matches the script.
- **Captions.** Whether captions are present, spelled correctly or readable.
  The masked band only keeps captions from hiding a still scene.
- **Sync by recognition.** Lip sync and whether a caption or an event lands
  on its spoken word. Only the total lengths of audio and video are compared.
- **Stream start times.** A file whose audio starts half a second after its
  picture, and runs half a second past its end, has two streams of the same
  length and passes.
- **Single frame timestamps.** Variable frame rate is detected from the
  container's frame rate fields and frame count. A container that stores
  neither, such as Matroska, can hide uneven frame spacing; a gap long
  enough then shows up as a frozen stretch.
- **Clipping before a lossy encode.** A lossy codec smooths clipped peaks,
  so the clipping check only finds full-scale runs that survive in the
  decoded samples. The true-peak check usually still fires.
- **More than the first video and the first audio stream.**
- **Loudness in channel layouts other than mono, stereo, 3.0, quad, 5.0
  and 5.1.** It is not measured for them; see VL0416.
- Rotation metadata, non-square pixels, interlacing, colour range and
  primaries, HDR metadata, bit rate, key frame spacing.
- Windows and macOS beyond the repository's CI tests. The code has only
  been used on Linux.

vidlint writes no files.

## Library

```rust,no_run
use vidlint::{lint, Error, Options, Profile};

fn main() -> Result<(), Error> {
    let mut profile = Profile::shorts();
    profile.set("mask_band", "0.64:0.76").map_err(Error::Usage)?;
    let report = lint("clip.mp4", &profile, &Options::default())?;
    for finding in &report.findings {
        println!("{} {} {}", finding.code, finding.severity, finding.message);
    }
    std::process::exit(report.exit_code);
}
```

`lint` returns a `Report` whenever the check could run and an `Error` when it
could not (`Error::exit_code()` gives 2 or 3, and `Error::kind()` the kind of
the table under "JSON output"). `facts` and `probe` return the measurements
alone. The modules `vidlint::picture` and `vidlint::sound` hold the
analysers; they take plain grey frames and float samples and need no ffmpeg,
so they can be used on frames and samples that never went through a file.

The module `vidlint::tools` finds and runs the two programs the way `lint`
does, for a command built on this library: `locate` finds one of them (an
explicit path, else the environment variables you name, in order, else
`PATH`), `version` asks a program which version it is, and `run` runs a
program to its end under a time limit.

The command is behind the feature `cli`, which is on by default and brings
the argument parser. A crate that uses only the library can depend on it with
`default-features = false`.

## How it runs ffmpeg

- ffmpeg and ffprobe are started directly with an argument vector. No shell
  is involved.
- The input is passed as `file:<path>`, so a name that starts with `-` or
  contains `:` is read as a file and never as an option or a protocol. Only
  the `file` protocol is allowed for the input, so a playlist inside the
  input cannot make ffmpeg open a network address.
- One kind of name is not covered: ffmpeg reads a still image whose name
  contains a pattern such as `%d` or `%03d` as a numbered image sequence.
  For a file named `frame%d.png` vidlint then reports on `frame0.png` and
  its neighbours, or says the file cannot be read when there are none.
  Video and audio files with such names are read as named.
- A playlist or script that points to other local files (ffmpeg's concat,
  hls, dash and imf formats) is reported as unreadable (VL0101) and is not
  decoded. ffprobe has by then opened the files it names in order to
  describe them; vidlint reports nothing from that description.
- Each run has a time limit (`--timeout`, default 600 s). A run that passes
  it is killed and vidlint exits with code 2. A running tool is also killed
  when vidlint stops early because of an error. The limit includes the wait
  for the tool's output to close, so a wrapper script that leaves a process
  behind cannot hold vidlint open.
- On Windows, when `ffmpeg` is a launcher shim, as some package managers put
  on `PATH`, stopping it at the time limit stops only the launcher: the
  ffmpeg it started can run on. This has not been tried on a Windows
  machine.
- `--ffmpeg` and `--ffprobe` take a path. A name without a directory part
  is looked up on `PATH` first and then in the working directory.
- Before the first use, each tool is asked for its version. A program that
  does not answer the way ffmpeg does is reported as a missing tool, not as
  a fault in your file. So is a file that cannot be started at all. An
  ffprobe that answers and then prints something other than its JSON is an
  environment problem as well (exit code 2), not an internal error.
- The picture and the sound are decoded at the same time by two ffmpeg
  processes. Decoded data is analysed as it arrives and not kept.
- A stream that decodes with errors is decoded a second time with one
  decoding thread, and that result is reported. With several threads ffmpeg
  repairs a damaged stream differently from run to run; with one, the
  report is the same every time. A damaged file therefore takes more than
  twice as long to check.

## Speed

Measured on a 4-core x86-64 virtual machine that was also busy with other
work (load average between 2.5 and 4.8): a 60 s, 1080x1920, 60 frames a
second H.264 file with AAC audio was checked in 10 to 12 s over three
runs. vidlint itself peaked at 7.5 MB of memory; the two ffmpeg processes
need more.

## Tests

```sh
cargo test -p vidlint
```

The analysis is tested on synthetic frames and samples without ffmpeg. When
ffmpeg with the `libx264` and `aac` encoders is present, the suite also builds
short clips
from ffmpeg's test sources, one clean and one for each planted fault (black,
frozen, low activity, too loud, too quiet, clipped, silence gap, no audio,
short audio, wrong size, wrong frame rate, wrong pixel format, index at the
end), and checks that each is reported under the right code and no other.
Without ffmpeg those tests print a note and are skipped; with
`VIDLINT_REQUIRE_FFMPEG=1` in the environment they fail instead, which is
what a CI job wants.

The examples of this README are run by the suite as well and compared with
what is printed here. Those that need no ffmpeg are compared on every
machine. Those made from `faulty.mp4` are compared when the installed ffmpeg
is 6.1: to the letter when it builds a file of the size shown above, and
with the numbers left out when it builds another. With any other ffmpeg
version they are not compared, and the test prints a note.

## Licence

MIT OR Apache-2.0.
