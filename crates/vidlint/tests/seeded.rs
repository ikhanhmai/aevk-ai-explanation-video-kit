//! Seeded defects: a clean clip must pass, and each clip with one planted
//! defect must be caught under the right code and nothing else.

mod common;

use common::{
    codes, pattern, small_shorts, tone, tools_or_skip, Recipe, CLIP_SECONDS, SMALL_H, SMALL_W,
};
use vidlint::{lint, Options, Profile, Report, Severity};

fn check(recipe: &Recipe, name: &str) -> Report {
    let clip = recipe.build(name);
    lint(clip.path(), &small_shorts(), &Options::default()).expect("the check runs")
}

/// Asserts that exactly the expected rules fired, each at error level.
fn assert_codes(report: &Report, expected: &[&str]) {
    assert_eq!(
        codes(report),
        expected,
        "findings: {:#?}\nfacts: {:#?}",
        report.findings,
        report.facts
    );
    assert!(report
        .findings
        .iter()
        .all(|f| f.severity == Severity::Error));
    assert_eq!(report.exit_code, i32::from(!expected.is_empty()));
}

fn near(actual: Option<f64>, expected: f64, tolerance: f64) -> bool {
    actual.is_some_and(|a| (a - expected).abs() <= tolerance)
}

#[test]
fn clean_clip_passes() {
    if !tools_or_skip("clean_clip_passes") {
        return;
    }
    let report = check(&Recipe::clean(), "clean");
    assert_codes(&report, &[]);
    assert!(report.is_clean());

    let facts = &report.facts;
    let container = facts.container.as_ref().unwrap();
    assert_eq!(container.fast_start, Some(true));
    assert_eq!((container.video_streams, container.audio_streams), (1, 1));
    let video = facts.video.as_ref().unwrap();
    assert_eq!(video.codec, "h264");
    assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!((video.width, video.height), (SMALL_W, SMALL_H));
    assert_eq!(video.frame_rate.unwrap().to_string(), "30/1");
    assert_eq!(video.frame_count, Some(180));
    assert_eq!(video.expected_frame_count, Some(180));
    assert_eq!(video.duration_s, Some(CLIP_SECONDS));
    let audio = facts.audio.as_ref().unwrap();
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.sample_rate, Some(48_000));
    assert_eq!(audio.channels, Some(2));
    let av = facts.av.as_ref().unwrap();
    assert!(av.audio_minus_video_s.abs() <= 0.1);
    let picture = facts.picture.as_ref().unwrap();
    assert_eq!(picture.frames, 180);
    assert_eq!(
        (picture.analysis_width, picture.analysis_height),
        (160, 284)
    );
    assert_eq!(picture.activity_step_frames, 3);
    assert!(picture.activity_median.unwrap() > 1.0);
    let sound = facts.sound.as_ref().unwrap();
    assert!(near(sound.integrated_lufs, -14.0, 0.3), "{sound:?}");
    assert!(near(sound.true_peak_dbtp, -13.5, 1.0), "{sound:?}");
    assert!(sound.decoded_s >= CLIP_SECONDS);
}

#[test]
fn clean_full_size_clips_pass_the_stock_profiles() {
    if !tools_or_skip("clean_full_size_clips_pass_the_stock_profiles") {
        return;
    }
    for (profile, width, height) in [
        (Profile::shorts(), 1080, 1920),
        (Profile::wide(), 1920, 1080),
    ] {
        let mut recipe = Recipe::clean();
        recipe.video = pattern(width, height, 60, 1.5);
        recipe.audio = Some(tone(common::TONE_AT_TARGET, 1.5));
        let clip = recipe.build(&format!("clean-{}", profile.name));
        let report = lint(clip.path(), &profile, &Options::default()).unwrap();
        assert_codes(&report, &[]);
        assert!(report.profile.overrides.is_empty());
        assert_eq!(
            report
                .facts
                .video
                .as_ref()
                .unwrap()
                .frame_rate
                .unwrap()
                .to_string(),
            "60/1"
        );
        assert_eq!(
            report.facts.picture.as_ref().unwrap().activity_step_frames,
            6
        );
        // The other profile rejects the same file for its size only.
        let other = if profile.name == "shorts" {
            Profile::wide()
        } else {
            Profile::shorts()
        };
        assert_codes(
            &lint(clip.path(), &other, &Options::default()).unwrap(),
            &["VL0203"],
        );
    }
}

#[test]
fn black_stretch_is_vl0301() {
    if !tools_or_skip("black_stretch_is_vl0301") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe
        .video
        .push_str(",drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,1.5,2.2)'");
    let report = check(&recipe, "black");
    assert_codes(&report, &["VL0301"]);
    let f = &report.findings[0];
    assert!(
        near(f.start_s, 1.5, 0.04) && near(f.end_s, 2.233, 0.04),
        "{f:?}"
    );
}

#[test]
fn frozen_stretch_is_vl0302() {
    if !tools_or_skip("frozen_stretch_is_vl0302") {
        return;
    }
    // One frame held for 45 more frames: 1.53 s without change.
    let mut recipe = Recipe::clean();
    recipe.video.push_str(&format!(
        ",loop=loop=45:size=1:start=60,trim=duration={CLIP_SECONDS}"
    ));
    let report = check(&recipe, "frozen");
    assert_codes(&report, &["VL0302"]);
    let f = &report.findings[0];
    assert!(
        near(f.start_s, 2.0, 0.07) && near(f.end_s, 3.533, 0.07),
        "{f:?}"
    );
    assert_eq!(report.facts.picture.as_ref().unwrap().frames, 180);
}

#[test]
fn low_activity_stretch_is_vl0303() {
    if !tools_or_skip("low_activity_stretch_is_vl0303") {
        return;
    }
    // 1.5 s of moving pattern, 3 s of a gradient that creeps sideways, 1.5 s
    // of moving pattern. The creep changes every frame a little, so the
    // picture is not frozen, but far less than the activity threshold.
    // Encoded without loss so that the encoder cannot round the creep away.
    let lively = pattern(SMALL_W, SMALL_H, 30, 1.5);
    let mut recipe = Recipe::clean();
    recipe.video = format!(
        "{lively}[a];color=c=gray:s={SMALL_W}x{SMALL_H}:r=30:d=3,format=yuv420p,\
         geq=lum='16+mod(X*0.37+T*0.8\\,200)':cb=128:cr=128[b];{lively}[c];\
         [a][b][c]concat=n=3:v=1:a=0"
    );
    recipe.video_options = vec![
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-qp",
        "0",
        "-pix_fmt",
        "yuv420p",
    ];
    let report = check(&recipe, "low-activity");
    assert_codes(&report, &["VL0303"]);
    let f = &report.findings[0];
    assert!(
        near(f.start_s, 1.5, 0.11) && near(f.end_s, 4.5, 0.11),
        "{f:?}"
    );
}

#[test]
fn too_loud_is_vl0411() {
    if !tools_or_skip("too_loud_is_vl0411") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.audio = Some(tone(0.398, CLIP_SECONDS)); // -8 dBFS
    let report = check(&recipe, "loud");
    assert_codes(&report, &["VL0411"]);
    assert!(near(
        report.facts.sound.as_ref().unwrap().integrated_lufs,
        -8.0,
        0.3
    ));
}

#[test]
fn too_quiet_is_vl0412() {
    if !tools_or_skip("too_quiet_is_vl0412") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.audio = Some(tone(0.0631, CLIP_SECONDS)); // -24 dBFS
    let report = check(&recipe, "quiet");
    assert_codes(&report, &["VL0412"]);
    assert!(near(
        report.facts.sound.as_ref().unwrap().integrated_lufs,
        -24.0,
        0.3
    ));
}

#[test]
fn clipped_audio_is_vl0414() {
    if !tools_or_skip("clipped_audio_is_vl0414") {
        return;
    }
    // For 20 ms at 2 s the tone is driven twenty times too hard and cut off
    // at full scale. Stored as PCM: a lossy codec would round the flat tops.
    // Commas inside an expression are escaped for the filter graph parser.
    let burst = "(0.2+3.8*between(t\\,2\\,2.02))*sin(2*PI*1000*t)";
    let clipped = format!("min(1\\,max(-1\\,{burst}))");
    let mut recipe = Recipe::clean();
    recipe.audio = Some(format!(
        "aevalsrc={clipped}|{clipped}:s=48000:d={CLIP_SECONDS}"
    ));
    recipe.audio_options = vec!["-c:a", "pcm_s16le"];
    recipe.extension = "mov";
    let report = check(&recipe, "clipped");
    // Samples at full scale are also a true peak above the ceiling.
    assert_codes(&report, &["VL0413", "VL0414"]);
    let f = &report.findings[1];
    assert!(
        near(f.start_s, 2.0, 0.005) && near(f.end_s, 2.02, 0.005),
        "{f:?}"
    );
    assert_eq!(f.unit, Some("samples"));
}

#[test]
fn unsupported_channel_layout_is_vl0416_and_loudness_is_not_judged() {
    if !tools_or_skip("unsupported_channel_layout_is_vl0416_and_loudness_is_not_judged") {
        return;
    }
    // The same tone in all eight channels of a 7.1 track. Weighting the
    // channels as if they were 5.1 would give a confident, wrong reading
    // (too loud); the layout is outside what the measurement supports, so
    // loudness must be left unjudged and said to be.
    let channels: Vec<String> = (0..8).map(|c| format!("c{c}=c0")).collect();
    let mut recipe = Recipe::clean();
    recipe.audio = Some(format!(
        "aevalsrc={}*sin(2*PI*1000*t):s=48000:d={CLIP_SECONDS},pan=7.1|{}",
        common::TONE_AT_TARGET,
        channels.join("|")
    ));
    recipe.audio_options = vec!["-c:a", "pcm_s16le"];
    recipe.extension = "mov";
    let clip = recipe.build("seven-one");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_eq!(codes(&report), ["VL0416"], "{:#?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("7.1"), "{}", f.message);
    assert_eq!(report.exit_code, 0);
    let audio = report.facts.audio.as_ref().unwrap();
    assert_eq!(audio.channels, Some(8));
    let sound = report.facts.sound.as_ref().unwrap();
    assert_eq!(sound.integrated_lufs, None, "{sound:?}");
    assert_eq!(sound.loudness_range_lu, None, "{sound:?}");
    // Peaks do not depend on the layout and are still measured.
    assert!(near(sound.true_peak_dbtp, -13.98, 0.3), "{sound:?}");
}

#[test]
fn silence_gap_is_vl0415() {
    if !tools_or_skip("silence_gap_is_vl0415") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.audio = Some(format!(
        "{},volume=0:enable='between(t,2,4.5)'",
        tone(common::TONE_AT_TARGET, CLIP_SECONDS)
    ));
    let report = check(&recipe, "silence");
    assert_codes(&report, &["VL0415"]);
    let f = &report.findings[0];
    assert!(
        near(f.start_s, 2.0, 0.05) && near(f.end_s, 4.5, 0.05),
        "{f:?}"
    );
}

#[test]
fn missing_audio_is_vl0401() {
    if !tools_or_skip("missing_audio_is_vl0401") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.audio = None;
    let clip = recipe.build("no-audio");
    let report = lint(clip.path(), &small_shorts(), &Options::default()).unwrap();
    assert_codes(&report, &["VL0401"]);
    assert!(report.facts.audio.is_none() && report.facts.sound.is_none());
    // The same file passes once a silent file is allowed.
    let mut allowed = small_shorts();
    allowed.set("require_audio", "false").unwrap();
    assert_codes(
        &lint(clip.path(), &allowed, &Options::default()).unwrap(),
        &[],
    );
}

#[test]
fn audio_shorter_than_video_is_vl0501() {
    if !tools_or_skip("audio_shorter_than_video_is_vl0501") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.audio = Some(tone(common::TONE_AT_TARGET, CLIP_SECONDS - 1.0));
    let report = check(&recipe, "audio-short");
    assert_codes(&report, &["VL0501"]);
    let av = report.facts.av.as_ref().unwrap();
    assert!((av.audio_minus_video_s + 1.0).abs() < 0.05, "{av:?}");
}

#[test]
fn wrong_size_is_vl0203() {
    if !tools_or_skip("wrong_size_is_vl0203") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.video = pattern(SMALL_H, SMALL_W, 30, CLIP_SECONDS);
    assert_codes(&check(&recipe, "wrong-size"), &["VL0203"]);
}

#[test]
fn wrong_frame_rate_is_vl0204() {
    if !tools_or_skip("wrong_frame_rate_is_vl0204") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.video = pattern(SMALL_W, SMALL_H, 25, CLIP_SECONDS);
    let report = check(&recipe, "wrong-rate");
    assert_codes(&report, &["VL0204"]);
    assert_eq!(
        report
            .facts
            .picture
            .as_ref()
            .unwrap()
            .analysis_frame_rate
            .to_string(),
        "25/1"
    );
}

#[test]
fn wrong_pixel_format_is_vl0202() {
    if !tools_or_skip("wrong_pixel_format_is_vl0202") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.video_options = vec![
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv444p",
    ];
    assert_codes(&check(&recipe, "wrong-pixel-format"), &["VL0202"]);
}

#[test]
fn index_at_the_end_is_vl0105() {
    if !tools_or_skip("index_at_the_end_is_vl0105") {
        return;
    }
    let mut recipe = Recipe::clean();
    recipe.mux_options = Vec::new();
    let report = check(&recipe, "index-at-end");
    assert_codes(&report, &["VL0105"]);
    assert_eq!(
        report.facts.container.as_ref().unwrap().fast_start,
        Some(false)
    );
}

#[test]
fn masked_band_lets_the_checks_see_past_captions() {
    if !tools_or_skip("masked_band_lets_the_checks_see_past_captions") {
        return;
    }
    // A still grey picture with a band at 64% to 76% of the height that
    // flickers ten times a second, as word-by-word captions would.
    let top = (f64::from(SMALL_H) * 0.64).round();
    let band = (f64::from(SMALL_H) * 0.12).round();
    let mut recipe = Recipe::clean();
    recipe.video = format!(
        "color=c=gray:s={SMALL_W}x{SMALL_H}:r=30:d={CLIP_SECONDS},\
         drawbox=x=0:y={top}:w=iw:h={band}:color=white:t=fill:enable='lt(mod(t,0.2),0.1)'"
    );
    let clip = recipe.build("captions");
    // Without a mask the flicker keeps the whole-frame measures busy.
    assert_codes(
        &lint(clip.path(), &small_shorts(), &Options::default()).unwrap(),
        &[],
    );
    // With the band masked, the still scene behind it is found.
    let mut masked = small_shorts();
    masked.set("mask_band", "0.62:0.78").unwrap();
    let report = lint(clip.path(), &masked, &Options::default()).unwrap();
    assert_codes(&report, &["VL0302", "VL0303"]);
    assert_eq!(
        report.facts.picture.as_ref().unwrap().mask_band,
        Some([0.62, 0.78])
    );
}
