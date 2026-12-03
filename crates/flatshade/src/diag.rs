//! Diagnostics: what strict loading reports when a scene is not acceptable.

use crate::escape::on_one_line;
use std::fmt;

/// One problem found while loading a scene.
///
/// Loading never stops at the first problem: [`crate::Scene::from_json`] returns every diagnostic it can
/// find in one pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable identifier, for example `FS0102`. See [`CODES`].
    pub code: &'static str,
    /// JSON pointer (RFC 6901) to the offending value; empty for the whole document.
    pub pointer: String,
    /// What the file contains.
    pub found: String,
    /// What would have been accepted.
    pub expected: String,
    /// A one-line suggestion, when there is an obvious one.
    pub hint: Option<String>,
}

/// One line: `CODE pointer: found ...; expected ... (hint: ...)`.
///
/// A key or a value of the file may hold anything, so every control character, line break and
/// invisible character is written as `\u{...}`: the line stays one line.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = if self.pointer.is_empty() {
            "(document)".to_string()
        } else {
            on_one_line(&self.pointer)
        };
        write!(
            f,
            "{} {}: found {}; expected {}",
            self.code,
            at,
            on_one_line(&self.found),
            on_one_line(&self.expected)
        )?;
        if let Some(h) = &self.hint {
            write!(f, " (hint: {})", on_one_line(h))?;
        }
        Ok(())
    }
}

impl Diagnostic {
    /// The diagnostic as a JSON object with the keys `code`, `severity`, `pointer`, `found`,
    /// `expected` and `hint`. Every loading diagnostic is an error, so `severity` is always
    /// `"error"`; `hint` is `null` when there is none.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code,
            "severity": "error",
            "pointer": self.pointer,
            "found": self.found,
            "expected": self.expected,
            "hint": self.hint,
        })
    }
}

/// Not valid JSON.
pub const SYNTAX: &str = "FS0001";
/// The same key appears twice in one object.
pub const DUPLICATE_KEY: &str = "FS0002";
/// A key the format does not define.
pub const UNKNOWN_KEY: &str = "FS0003";
/// A required key is missing.
pub const MISSING_KEY: &str = "FS0004";
/// A value has the wrong JSON type or shape.
pub const WRONG_TYPE: &str = "FS0005";
/// `format` is neither `"flatshade/0.0"` nor `"flatshade/0.1"`.
pub const FORMAT: &str = "FS0101";
/// A colour is not `#rgb`, `#rrggbb` or `#rrggbbaa`.
pub const COLOUR: &str = "FS0102";
/// A number is outside its allowed range.
pub const RANGE: &str = "FS0103";
/// Frame width or height is not a whole number from 1 to 4096.
pub const FRAME_SIZE: &str = "FS0104";
/// Two objects share an id.
pub const DUPLICATE_ID: &str = "FS0105";
/// An id is empty, reserved, or uses characters outside `A-Z a-z 0-9 _ . -`.
pub const BAD_ID: &str = "FS0106";
/// An object `type` the format does not define.
pub const UNKNOWN_TYPE: &str = "FS0107";
/// A profile has fewer than 3 or more than 256 vertices.
pub const PROFILE_SIZE: &str = "FS0108";
/// A profile crosses itself, or touches itself so that it cannot be filled.
pub const PROFILE_CROSSES: &str = "FS0109";
/// The camera cannot produce a picture (position equals target, or `far` is not beyond `near`).
pub const CAMERA: &str = "FS0110";
/// A colour carries transparency where only opaque colours are supported (also a gradient stop).
pub const ALPHA: &str = "FS0111";
/// An arrow, cylinder or prism has no extent (zero length, both radii zero, front equal to back).
pub const DEGENERATE: &str = "FS0112";
/// A `parent` that names no group, a cycle of groups, or groups nested deeper than 4.
pub const PARENT: &str = "FS0113";
/// A label with a `parent`: labels are placed in screen space, no group moves them.
pub const PARENT_ON_LABEL: &str = "FS0114";
/// A timeline event names an object that does not exist.
pub const UNKNOWN_TARGET: &str = "FS0201";
/// A property that cannot be animated on that kind of object.
pub const UNKNOWN_PROPERTY: &str = "FS0202";
/// An easing name the format does not define.
pub const UNKNOWN_EASING: &str = "FS0203";
/// A morph target whose vertex count differs from the object's profile.
pub const MORPH_COUNT: &str = "FS0204";
/// Two events animate the same property of the same object at overlapping times.
pub const EVENT_OVERLAP: &str = "FS0205";
/// A timeline verb (`do`) the format does not define, or one used on the wrong kind of object.
pub const UNKNOWN_VERB: &str = "FS0206";
/// An event starts after the scene has ended.
pub const EVENT_LATE: &str = "FS0207";
/// A font family and weight that is not loaded.
pub const UNKNOWN_FONT: &str = "FS0301";
/// A character with no glyph in the chosen font.
pub const MISSING_GLYPH: &str = "FS0302";
/// The scene contains text but the library was built without the `text` feature.
pub const NO_TEXT_SUPPORT: &str = "FS0303";
/// Caption words or chunks are empty, out of order or overlapping, or a chunk starts at or
/// after the scene's last frame.
pub const CAPTION_TIMING: &str = "FS0304";
/// More faces than one frame can address.
pub const TOO_MANY_FACES: &str = "FS0401";

/// Every loading diagnostic code with a one-line meaning.
pub const CODES: &[(&str, &str)] = &[
    (SYNTAX, "not valid JSON"),
    (DUPLICATE_KEY, "the same key appears twice in one object"),
    (UNKNOWN_KEY, "a key the format does not define"),
    (MISSING_KEY, "a required key is missing"),
    (WRONG_TYPE, "a value has the wrong JSON type or shape"),
    (
        FORMAT,
        "`format` is neither \"flatshade/0.0\" nor \"flatshade/0.1\"",
    ),
    (COLOUR, "a colour is not #rgb, #rrggbb or #rrggbbaa"),
    (RANGE, "a number is outside its allowed range"),
    (
        FRAME_SIZE,
        "frame width or height is not a whole number from 1 to 4096",
    ),
    (DUPLICATE_ID, "two objects share an id"),
    (
        BAD_ID,
        "an id is empty, reserved or uses characters outside A-Z a-z 0-9 _ . -",
    ),
    (UNKNOWN_TYPE, "an object type the format does not define"),
    (
        PROFILE_SIZE,
        "a profile has fewer than 3 or more than 256 vertices",
    ),
    (
        PROFILE_CROSSES,
        "a profile crosses itself, or touches itself so that it cannot be filled",
    ),
    (
        CAMERA,
        "the camera position equals its target, or far is not beyond near",
    ),
    (
        ALPHA,
        "a colour carries transparency where only opaque colours are supported",
    ),
    (DEGENERATE, "an arrow, cylinder or prism has no extent"),
    (
        PARENT,
        "a parent that names no group, a cycle of groups, or groups nested deeper than 4",
    ),
    (PARENT_ON_LABEL, "a label with a parent"),
    (
        UNKNOWN_TARGET,
        "a timeline event names an object that does not exist",
    ),
    (
        UNKNOWN_PROPERTY,
        "a property that cannot be animated on that kind of object",
    ),
    (UNKNOWN_EASING, "an easing name the format does not define"),
    (
        MORPH_COUNT,
        "a morph target whose vertex count differs from the object's profile",
    ),
    (
        EVENT_OVERLAP,
        "two events animate the same property of the same object at overlapping times",
    ),
    (
        UNKNOWN_VERB,
        "a timeline verb the format does not define, or one used on the wrong kind of object",
    ),
    (EVENT_LATE, "an event starts after the scene has ended"),
    (UNKNOWN_FONT, "a font family and weight that is not loaded"),
    (
        MISSING_GLYPH,
        "a character with no glyph in the chosen font",
    ),
    (
        NO_TEXT_SUPPORT,
        "the scene contains text but this build has no text support",
    ),
    (
        CAPTION_TIMING,
        "caption words or chunks are empty, out of order or overlapping, or a chunk starts too late",
    ),
    (
        TOO_MANY_FACES,
        "more faces than one frame can address (65535)",
    ),
];
