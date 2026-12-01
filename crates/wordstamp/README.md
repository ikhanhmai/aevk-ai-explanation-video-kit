# wordstamp

Part of the [AI Explanation Video Kit](https://github.com/ikhanhmai/aevk-ai-explanation-video-kit).

Word timelines for narrated video, and the captions made from them.

A *word timeline* is a JSON file that says when each word of a script is spoken. wordstamp defines
that file format, checks a file strictly, and derives three things from it:

- **anchors**: a `{sentence, token, text}` position that resolves to a time, and stops resolving
  when the script no longer has that word at that position;
- **caption chunks** of one or two words, the form used for short vertical video, where the second
  word of a chunk appears when it is spoken;
- **subtitle files** in SRT, WebVTT and ASS.

It is a library and a command, `wordstamp`. Same input, same output bytes.

**It does not listen to audio.** Making a timeline from a recording (forced alignment) is not
included yet: today the times have to come from somewhere else, for example from the durations a
speech synthesiser reports, or from another aligner whose output you convert to this format.

Status: pre-release; formats and flags will change.

## Install

From crates.io:

```sh
cargo install --locked wordstamp
```

Or from a clone of the repository:

```sh
cargo install --locked --path crates/wordstamp
```

or build without installing (the binary is then `target/release/wordstamp`):

```sh
cargo build --release -p wordstamp
```

Developed and tested with Rust 1.97 on Linux x86-64. The examples below are run from
`crates/wordstamp`.

## The word timeline format

```json
{
  "format": "wordstamp/timeline/0.0",
  "sentences": [
    {
      "id": "s01",
      "text": "A small push lifts a heavy load.",
      "words": [
        {"text": "A", "start": 0.10, "end": 0.18},
        {"text": "small", "start": 0.20, "end": 0.45},
        {"text": "push", "start": 0.45, "end": 0.80},
        {"text": "lifts", "start": 0.85, "end": 1.10},
        {"text": "a", "start": 1.10, "end": 1.18},
        {"text": "heavy", "start": 1.20, "end": 1.50},
        {"text": "load.", "start": 1.50, "end": 1.95}
      ]
    }
  ]
}
```

| Key | Required | Meaning |
|---|---|---|
| `format` | yes | The string `wordstamp/timeline/0.0`. The name carries the version of the format. |
| `sentences` | yes | The sentences in the order they are spoken. May be empty. |
| `sentences[].id` | yes | 1 to 64 characters from `A-Z a-z 0-9 _ . -`, unique in the file. |
| `sentences[].text` | no | The sentence as written in the script. |
| `sentences[].words` | yes | The words of the sentence, at least one. |
| `words[].text` | yes | What a caption shows for the word: `push`, `load.`, `45%`, `$5`, `-40`. |
| `words[].start`, `words[].end` | yes | When the word is spoken, in seconds from the start of the audio. |

The rules, each with the code it is reported under:

- The file is valid JSON in UTF-8 (WS0001); a byte order mark in front of it is ignored. No key is
  repeated (WS0002), there are no keys other than the ones above (WS0003), none of the required
  ones is missing (WS0004) and every value has the type shown (WS0005).
- `format` is exactly `wordstamp/timeline/0.0` (WS0101).
- Sentence ids are well formed (WS0102) and unique (WS0103). Every sentence has a word (WS0104).
- A word shows something (WS0105): it is not empty and not made only of invisible characters. It
  contains no white space and no control characters (WS0106), so a word is one token.
- A time is a number from 0 to 86400 (WS0107). Times are rounded to the nearest microsecond when
  the file is read, and compared after that.
- A word starts before it ends (WS0108).
- Words are in time order and do not overlap, inside a sentence and from one sentence to the next
  (WS0109). A word may start exactly when the one before it ends. Pauses are simply gaps.
- When a sentence has a `text`, its words are that text split at white space, token for token
  (WS0110). Runs of spaces, tabs and line breaks in the text do not matter; capitals, punctuation
  and symbols do, because the word text is what the captions show. This is what stops an edited
  sentence from keeping the timings of its old wording.

A check reports the problems it finds together, up to 1000 of them. When a file has more, the check
stops there and the list ends with one line that says so (WS0006).

`timelines/lift.json` is a sample with three sentences. Its times were written by hand; it does not
belong to any audio.

## Commands

```text
wordstamp <command> [FILE] [options]
```

`FILE` is a word timeline. Without `FILE`, or with `-`, the timeline is read from standard input.
A file whose name starts with `-` goes after `--`: `wordstamp validate -- -odd.json`.
Every command takes `--json` (print one JSON document on standard output instead of text) and
`--help` (print help and do nothing else). `wordstamp --version` prints the version.

### validate

Reads the timeline strictly and prints the problems it finds together, not only the first (and not
more than 1000).

```text
$ wordstamp validate timelines/lift.json
valid: timelines/lift.json: 3 sentences, 31 words, 11 s
```

A file with several mistakes (exit code 1):

```text
$ wordstamp validate tests/fixtures/invalid/many-problems.json
WS0101 /format: found "wordstamp/timeline/1.0"; expected "wordstamp/timeline/0.0" (hint: this version of wordstamp reads only wordstamp/timeline/0.0)
WS0109 /sentences/0/words/2/start: found a start at 0.4 s while the word before it ends at 0.45 s; expected a start at 0.45 s or later: words are in time order and do not overlap (hint: the word before it is /sentences/0/words/1)
WS0003 /sentences/0/words/3/score: found the unknown key "score"; expected one of: text, start, end
WS0108 /sentences/0/words/4: found a word that starts at 1.1 s and ends at 1.1 s; expected a start before the end, by at least a microsecond
WS0110 /sentences/0/words: found 6 words; expected 7 words, one for each token of the sentence text (the text goes on with "load.") (hint: the words must be the text split at white space; time the sentence again after editing it)
WS0103 /sentences/1/id: found the id "s01" a second time; expected an id no other sentence has (hint: it is first used at /sentences/0/id)
WS0105 /sentences/1/words/0/text: found an empty string; expected a word with visible text (hint: remove the word; a pause needs no entry)
WS0004 /sentences/1/words/1: found no key "start"; expected "start" with the start in seconds (hint: add "start" to the object at /sentences/1/words/1)
WS0003 /sentences/1/words/1/strat: found the unknown key "strat"; expected one of: text, start, end (hint: did you mean "start"?)
WS0106 /sentences/1/words/1/text: found "lift up" with white space (U+0020); expected one word without white space or control characters (hint: give each word its own entry and times)
WS0107 /sentences/1/words/1/end: found -1; expected a time from 0 to 86400 seconds
invalid timeline: 11 problems
$ echo $?
1
```

Each line is a diagnostic: a stable code, a JSON pointer into the file, what was found, what was
expected and, where there is an obvious one, a hint. A diagnostic is always one line. A control
character, a line break or an invisible character in a value that a message shows (a key that a
pointer names, a word, a file name, something typed on the command line) is printed as `\u{...}`
with at least four hexadecimal digits: a line break is `\u{000a}`, a tab `\u{0009}`. With `--json`
the pointer is the exact one:

```text
$ wordstamp validate tests/fixtures/invalid/words-overlap.json --json
{
  "command": "validate",
  "diagnostics": [
    {
      "code": "WS0109",
      "expected": "a start at 0.45 s or later: words are in time order and do not overlap",
      "found": "a start at 0.4 s while the word before it ends at 0.45 s",
      "hint": "the word before it is /sentences/0/words/0",
      "pointer": "/sentences/0/words/1/start",
      "severity": "error"
    }
  ],
  "exit_code": 1,
  "file": "tests/fixtures/invalid/words-overlap.json",
  "ok": false
}
```

When one time is wrong, only the place where time runs backwards is reported, not every word after
it.

### chunk

Cuts the timeline into caption chunks and writes them as JSON, one chunk per line.

```text
$ wordstamp chunk timelines/lift.json | head -n 6
{"chunks": [
  {"words": [{"text": "A", "start": 0.1}, {"text": "small", "start": 0.2}], "end": 0.45},
  {"words": [{"text": "push", "start": 0.45}, {"text": "lifts", "start": 0.85}], "end": 1.1},
  {"words": [{"text": "a", "start": 1.1}, {"text": "heavy", "start": 1.2}], "end": 1.5},
  {"words": [{"text": "load.", "start": 1.5}], "end": 2.25},
  {"words": [{"text": "Oil", "start": 2.4}, {"text": "cannot", "start": 2.62}], "end": 3.0},
```

A chunk appears with its first word. Each word carries its own `start`, which is when it appears:
the start of the word in the timeline, unchanged. `end` is when the chunk leaves the screen. The
output holds nothing else. It is the shape that the `chunks` of the `captions` block in a
`flatshade` scene take; [Captions in a scene](#captions-in-a-scene) shows how to put them there.

The rules:

- Going through the words in order, a word is joined with the next one unless
  - the next word belongs to another sentence;
  - the word ends a clause: it ends with `.` `,` `;` `:` `!` `?` or `…`, optionally followed by
    closing quotes or brackets, or it ends with a dash (`—`, `–` or `--`);
  - the two words and the space between them are more characters than the width guard
    (`--max-chars`, default 18);
  - the pause between the two words is longer than the hold (`--max-hold`, default 0.3 s);
  - `--max-words 1` was given.
- A chunk ends when the next chunk appears, or `--max-hold` after its last word has ended,
  whichever is first. So a chunk never overlaps the next one, and captions leave the screen during
  a pause.
- A chunk is kept for at least `--min-display` (default 0.1 s) when the next chunk allows that.
  When the next chunk starts sooner, the chunk still ends there, because a word is never shown
  late, and a warning (WS0301) names the chunk.
- The display text is the word text, exactly: `%`, `$`, minus signs, decimals and capitals are
  kept. `--lowercase` and `--strip-punctuation` are style choices and are off unless given.
- A single word longer than the width guard stays one chunk, and a warning (WS0302) names it.

The width guard counts characters (Unicode scalar values), not pixels. Whether a chunk fits the
frame in a given font is a question for the renderer: `flatshade check` measures every caption
chunk of a scene in the scene's font and reports one that does not fit the frame or its margin.
So a WS0302 warning is a reason to run that check, not a verdict.

```text
$ wordstamp chunk timelines/lift.json --lowercase --strip-punctuation | tail -n 5
  {"words": [{"text": "20", "start": 8.2}, {"text": "times", "start": 8.52}], "end": 8.84},
  {"words": [{"text": "harder", "start": 8.84}], "end": 9.5},
  {"words": [{"text": "but", "start": 9.5}, {"text": "moves", "start": 9.64}], "end": 9.96},
  {"words": [{"text": "95%", "start": 9.96}, {"text": "less", "start": 10.6}], "end": 11.3}
]}
```

`--strip-punctuation` removes `.` `,` `;` `:` `!` `?` and `…` from the end of a word and nothing
else: `45%.` becomes `45%`, `3.5` stays `3.5`, and closing quotes or brackets after the punctuation
are kept. It knows no abbreviations: `U.S.` becomes `U.S`.

Warnings go to standard error and do not change the exit code. They are listed up to 1000; when
there are more, the list ends with one line that says so (WS0007), and the chunks are complete all
the same. With one word per chunk, the "A" that opens the third sentence is on screen for 0.08 s:

```text
$ wordstamp chunk timelines/lift.json --max-words 1 --out words.json
31 chunks from 31 words written to words.json (1 warning)
WS0301 warning /sentences/2/words/0: found the chunk "A" on screen for 0.08 s; expected at least 0.1 s, the minimum display time (hint: the next chunk starts at 6.08 s and chunks never overlap)
```

Options: `--out <FILE>` (or `-o`), `--max-words <1|2>`, `--max-chars <N>`, `--max-hold <SECONDS>`,
`--min-display <SECONDS>`, `--lowercase`, `--strip-punctuation`. An option that takes a value may
be given once.

#### Captions in a scene

wordstamp does not write into a scene. The chunks go into the `captions` block of a `flatshade`
scene with any tool that edits JSON. An example that needs the `jq` command, where `scene.json`
stands for a scene of your own that has a `captions` block:

```sh
wordstamp chunk timelines/lift.json --lowercase --strip-punctuation --out c.json
jq --slurpfile c c.json '.captions.chunks = $c[0].chunks' scene.json > with-captions.json
```

The second line replaces the chunks of the block and keeps its style. Then
`flatshade validate with-captions.json` reads the result, and `flatshade check` measures the
captions.

The renderer is stricter about time than this format is. A scene lasts at most 3600 s, so the
renderer takes caption times up to 3600 s, where a timeline may run to 86400 s. And every chunk
has to start before the last frame of the scene; one that does not is an error there, while a
chunk that only ends after the scene is cut off at its end. The sample timeline runs for 11 s and
its last chunk starts at 9.96 s; for a shorter scene, cut the timeline first.

### export

Chunks the timeline as `chunk` does and writes one caption per chunk. It takes the options of
`chunk`, except that `--per-word` (one caption per word) stands in for `--max-words 1`.

```text
$ wordstamp export timelines/lift.json --format srt | head -n 11
1
00:00:00,100 --> 00:00:00,450
A small

2
00:00:00,450 --> 00:00:01,100
push lifts

3
00:00:01,100 --> 00:00:01,500
a heavy
```

```text
$ wordstamp export timelines/lift.json --format vtt --per-word --min-display 0 | head -n 9
WEBVTT

00:00:00.100 --> 00:00:00.200
A

00:00:00.200 --> 00:00:00.450
small

00:00:00.450 --> 00:00:00.850
```

SRT and WebVTT are timed to the millisecond. They cannot time a word inside a caption, so in these
two formats both words of a chunk are shown from the start of the chunk.

ASS can. `--format ass` writes one event per chunk, timed to the centisecond, and hides each later
word until its own start with override tags:

```text
$ wordstamp export timelines/lift.json --format ass | tail -n 3
Dialogue: 0,0:00:08.84,0:00:09.50,Caption,,0,0,0,,harder,
Dialogue: 0,0:00:09.50,0:00:09.96,Caption,,0,0,0,,but {\alpha&HFF&\t(140,140,\alpha&H00&)}moves
Dialogue: 0,0:00:09.96,0:00:11.30,Caption,,0,0,0,,95% {\alpha&HFF&\t(640,640,\alpha&H00&)}less.
```

`{\alpha&HFF&\t(140,140,\alpha&H00&)}moves` means: transparent, then opaque from 140 ms into the
event. The whole line is laid out once, so the first word does not move when the second appears.
The offsets are milliseconds, so a word inside a chunk appears at its millisecond even though the
event starts on a centisecond. `--pop-ms <N>` fades each word in over N milliseconds instead of
showing it at once. There is no scale animation: scaling one word would move the others.

Options for ASS only: `--play-res <WxH>` (default `1080x1920`), `--font <NAME>` (default `Arial`;
the renderer must have the font, nothing is embedded), `--font-size <N>` (default 96),
`--margin-v <N>` (distance from the bottom of the frame, default a quarter of the height),
`--pop-ms <N>` (default 0). The file has one style, white text with a dark outline, centred; edit
the `Style:` line for anything else.

Timestamps are the nearest millisecond (SRT, WebVTT) or centisecond (ASS) to the exact time, halves
rounded up. A caption shorter than one such step would come out empty; it is written one step long
instead, later captions wait if they have to, and a warning (WS0401) names each caption that was
moved. The warnings of chunking and these are one list, with the limit of 1000 described under
`chunk`.

#### Text that looks like markup

A word may contain characters that a subtitle format treats specially.

```text
$ wordstamp export tests/fixtures/valid/tricky-text.json --format vtt | head -n 7
WEBVTT

00:00:00.500 --> 00:00:01.700
{x} a--&gt;b

00:00:02.000 --> 00:00:03.200
&lt;i&gt; &amp;amp;
```

```text
$ wordstamp export tests/fixtures/valid/tricky-text.json --format ass | tail -n 6 | head -n 2
Dialogue: 0,0:00:00.50,0:00:01.70,Caption,,0,0,0,,\{x\} {\alpha&HFF&\t(500,500,\alpha&H00&)}a-->b
Dialogue: 0,0:00:02.00,0:00:03.20,Caption,,0,0,0,,<i> {\alpha&HFF&\t(500,500,\alpha&H00&)}&amp;
```

| Format | What is done | Limits |
|---|---|---|
| WebVTT | `&`, `<` and `>` are written as `&amp;`, `&lt;` and `&gt;`. | None known. |
| ASS | `{` and `}` are written as `\{` and `\}`. A backslash is followed by a word joiner (U+2060, which draws nothing) so that it cannot form `\N`, `\n` or `\h` with the next letter. | `\{` is understood by libass (checked with the libass 0.17 that ffmpeg 6.1 uses); other renderers may show it differently. The word joiner stays in the text if the file is edited by hand. |
| SRT | Nothing: SRT has no escape syntax, so the text is written unchanged. A word cannot contain a line break, so it cannot end a caption or start another one. | Players differ in what they read as styling. ffmpeg 6.1, reading an SRT file, keeps `a-->b` as text; drawing one, it hides a word such as `{x}`, takes `<i>` for italics and `\N` for a line break. Use ASS when such a word must be drawn as written. |

The test suite checks the first two rows by reading the exports back and, where ffmpeg is
installed, by letting ffmpeg read the WebVTT file and libass draw the ASS file.

### resolve

Turns an anchor into the start time of its word, in seconds. An anchor is a sentence id, the
position of a word in that sentence counted from 0, and the word expected there.

```text
$ wordstamp resolve timelines/lift.json --sentence s01 --token 2 --text push
0.45
```

If the script was edited and another word is at that position now, the anchor does not resolve
(exit code 1), and the hint says where the word went:

```text
$ wordstamp resolve timelines/lift.json --sentence s01 --token 1 --text push
WS0203 /sentences/0/words/1/text: found "small"; expected "push", the text of the anchor (hint: "push" is token 2 of the sentence now)
$ echo $?
1
```

This is the point of the text in an anchor: an index alone would silently move a cue to another
word. Trailing `.` `,` `;` `:` `!` `?` and `…` are ignored on both sides, so `load` matches `load.`
and adding a comma does not break an anchor. Capitals and symbols are compared: `40` does not match
`-40%`.

```text
$ wordstamp resolve timelines/lift.json --sentence s03 --token 13 --text 95% --json
{
  "anchor": {
    "sentence": "s03",
    "text": "95%",
    "token": 13
  },
  "command": "resolve",
  "diagnostics": [],
  "end": 10.6,
  "exit_code": 0,
  "file": "timelines/lift.json",
  "ok": true,
  "pointer": "/sentences/2/words/13",
  "start": 9.96,
  "word": "95%"
}
```

## Where output goes

| | Text mode | With `--json` |
|---|---|---|
| `validate` | The report on standard output. | One document on standard output. |
| `chunk`, `export` without `--out` | The chunks or captions on standard output; warnings and errors on standard error. | One document on standard output, with the chunks under `chunks` or the captions under `text`. |
| `chunk`, `export` with `--out` | The file; one summary line on standard output; warnings and errors on standard error. | The file; one document on standard output with the path under `out`. |
| `resolve` | The start time on standard output; the reason for a failure on standard error. | One document on standard output. |

A file given to `--out` is written under a temporary name in the same directory and renamed when it
is complete. When the timeline is invalid nothing is written and an existing file is left as it
was. A file that is replaced passes its permissions on to the new one. A symbolic link is
followed: the file it names is replaced and the link stays. A device or a named pipe
(`--out /dev/null`) is not replaced: the output is written into it.

When standard output is a pipe and its reader stops early, as in `wordstamp chunk ... | head`,
wordstamp stops writing and ends as it would have otherwise; that is not an error.

The JSON document is one object. It always has `command` (the name of the command, or `null` when
none was recognised), `ok` (whether the exit code is 0) and `exit_code`. When the command did its
work (exit code 0 or 1) it also has `diagnostics` and `file` (the timeline as it was named, `-`
for standard input), and on success:

| Command | Keys |
|---|---|
| `validate` | `sentences`, `words` (counts), `duration` (the end of the last word, in seconds) |
| `chunk` | `words`, `count` (chunks), `out` (the path, or `null`), and `chunks` when `out` is `null` |
| `export` | `format`, `count` (captions), `out`, and `text` when `out` is `null` |
| `resolve` | `anchor`, `start`, `end`, `pointer` (to the word in the timeline), `word` |

Each entry of `diagnostics` has `code`, `severity` (`error` or `warning`), `pointer`, `found`,
`expected` and `hint` (`null` when there is none). Warnings leave `ok` true. Times are in seconds
with at most six decimals.

When the command could not do its work (exit code 2 or 3) the document has no result: beside the
three keys above it holds only `error`, with a `kind` and a `message`. The message is printed on
standard error as well, with or without `--json`.

| `kind` | Exit code | Meaning |
|---|---|---|
| `usage` | 2 | The command line is wrong: an unknown command or option, a value that is not accepted, an option that takes a value given twice. |
| `input` | 2 | The timeline cannot be read: no such file, a directory, more than 64 MiB. |
| `output` | 2 | The result cannot be written, to the file given to `--out` or to standard output. |
| `internal` | 3 | A failure inside wordstamp that was not foreseen. |

wordstamp runs no other program, so it has no failure of the kind `environment`.

```text
$ wordstamp validate timelines --json
wordstamp: cannot read timelines: it is a directory
{
  "command": "validate",
  "error": {
    "kind": "input",
    "message": "cannot read timelines: it is a directory"
  },
  "exit_code": 2,
  "ok": false
}
$ echo $?
2
```

After a usage problem, and only then, the last line on standard error points to the help. The
problems of a command line are reported together:

```text
$ wordstamp chunk timelines/lift.json --max-words 3 --max-hold soon --out a.json -o b.json
wordstamp: --out given more than once
wordstamp: --max-words "3": expected 1 or 2
wordstamp: --max-hold "soon": expected a number of seconds from 0 to 3600
Try 'wordstamp chunk --help'.
$ echo $?
2
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success. Warnings do not change this. |
| 1 | The timeline is invalid, or the anchor does not resolve. |
| 2 | Usage or environment problem: an unknown command or option, a value that is not accepted, a file that cannot be read or written. |
| 3 | Internal error: a failure inside wordstamp that was not foreseen. Please report it. |

## Diagnostic codes

| Code | Level | Meaning |
|---|---|---|
| WS0001 | error | Not valid JSON, or not UTF-8. |
| WS0002 | error | The same key appears twice in one object. |
| WS0003 | error | A key the format does not define. |
| WS0004 | error | A required key is missing. |
| WS0005 | error | A value has the wrong JSON type. |
| WS0006 | error | More problems than are listed: the check stopped after 1000. |
| WS0007 | warning | More warnings than are listed: the list stops after 1000. |
| WS0101 | error | `format` is not `wordstamp/timeline/0.0`. |
| WS0102 | error | A sentence id is empty, longer than 64 characters or uses characters outside `A-Z a-z 0-9 _ . -`. |
| WS0103 | error | Two sentences share an id. |
| WS0104 | error | A sentence has no words. |
| WS0105 | error | A word has no visible text. |
| WS0106 | error | A word contains white space or a control character. |
| WS0107 | error | A time is not finite, is negative or is beyond 86400 seconds. |
| WS0108 | error | A word does not start before it ends. |
| WS0109 | error | A word starts before the word in front of it has ended. |
| WS0110 | error | The words of a sentence are not its text split at white space. |
| WS0201 | error | An anchor names a sentence id the timeline does not have. |
| WS0202 | error | An anchor's token index is beyond the last word of its sentence. |
| WS0203 | error | The word at an anchor's position is not the anchor's text. |
| WS0301 | warning | A caption chunk is on screen for less than the minimum display time. |
| WS0302 | warning | A single word is wider than the width guard. |
| WS0401 | warning | A caption is shorter than the time resolution of the export format, so its times were moved. |
| WS0402 | error | An ASS option cannot be written into the file (library only; the command reports it as a usage problem). |

## Library

```rust
use wordstamp::{ass, chunk, srt, webvtt, Anchor, AssOptions, ChunkOptions, Timeline};

let json = std::fs::read_to_string("timelines/lift.json").unwrap();
let timeline = match Timeline::from_json(&json) {
    Ok(timeline) => timeline,
    Err(diagnostics) => {
        for d in &diagnostics {
            eprintln!("{d}");
        }
        return;
    }
};

let cue = Anchor { sentence: "s01".into(), token: 2, text: "push".into() };
assert_eq!(timeline.resolve(&cue).unwrap().start, 0.45);

let chunks = chunk(&timeline, &ChunkOptions::default());
assert_eq!(chunks.chunks().len(), 17);
let renderer_input: String = chunks.to_json();
let subrip: String = srt(&chunks).text;
let vtt: String = webvtt(&chunks).text;
let substation: String = ass(&chunks, &AssOptions::default()).unwrap().text;
assert!(renderer_input.starts_with('{'));
assert!(subrip.starts_with("1\n"));
assert!(vtt.starts_with("WEBVTT"));
assert!(substation.starts_with("[Script Info]"));
```

A `Timeline` can only be built through `Timeline::from_json`, `Timeline::from_slice` or
`Timeline::new`, which all apply the rules above, and `Chunks` only through `chunk`. The functions
that take them therefore have no way to fail on their content. `Timeline::to_json` writes the
format back.

`Chunks::warnings` and the `warnings` of an export each hold at most 1000 warnings, closed by one
WS0007 notice when there were more; `diag::join_warnings` makes one such list of several.

The reader does not work when the `arbitrary_precision` feature of `serde_json` is switched on
anywhere in the same build: with it every number in a timeline is refused as not being a number
(WS0005). Nothing in this crate switches it on.

The library does no file or network access and builds for `wasm32-unknown-unknown` without the
`cli` feature:

```sh
cargo build -p wordstamp --lib --no-default-features --target wasm32-unknown-unknown
```

## What it does not do yet

- **No alignment.** It does not read audio and cannot produce a timeline from a recording. There
  is also no converter from the output of other aligners or speech tools.
- **No pixel widths.** The width guard counts characters. It does not know the font.
- **No knowledge of language.** A word is a token without white space, so text in a script that is
  written without spaces has to arrive already cut into words. Clause ends are found by
  punctuation only, so `U.S.` and `Dr.` end a clause. Text is compared as given, without Unicode
  normalisation.
- **Greedy chunking.** Words are paired from left to right. It does not rearrange pairs to give a
  short word more time on screen; it reports the short chunk instead. The minimum display time is
  measured for the chunk, from its first word: a second word that appears just before its chunk
  leaves is not reported.
- **One line, one style.** A chunk is one line. The ASS export has one style and shows words by
  transparency only.
- **One anchor per run.** `resolve` takes a single anchor; resolving many means calling the
  library, or the command once for each.
- **Export only.** It does not read SRT, WebVTT or ASS.

## Licence

MIT or Apache-2.0, at your option.
