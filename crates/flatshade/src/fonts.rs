//! The fonts a scene may refer to.

use std::fmt;
use std::sync::Arc;

/// The licence of the fonts [`FontSet::bundled`] embeds: the Poppins copyright notice and the SIL
/// Open Font License 1.1, as in the crate's `fonts/OFL.txt`.
///
/// A program built with the `bundled-fonts` feature carries the two fonts in its binary. The
/// licence asks that its text travels with every copy of the fonts, so such a program should be
/// able to print this text; the `flatshade` command does with `--licences`.
#[cfg(feature = "bundled-fonts")]
pub const BUNDLED_FONT_LICENCE: &str = include_str!("../fonts/OFL.txt");

/// One loaded font file.
pub(crate) struct FontFace {
    pub family: String,
    pub weight: u16,
    // Read only when the `text` feature is on.
    #[cfg_attr(not(feature = "text"), allow(dead_code))]
    pub data: Vec<u8>,
}

/// Why a font could not be added to a [`FontSet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontError {
    /// The bytes are not a font this library can read.
    Unreadable,
    /// The family name is empty.
    EmptyFamily,
    /// The weight is not between 1 and 1000.
    BadWeight(u16),
    /// A font with this family and weight is already in the set.
    Duplicate {
        /// Family name of the font already present.
        family: String,
        /// Weight of the font already present.
        weight: u16,
    },
    /// The font file does not name its own family.
    NoFamilyName,
    /// The library was built without the `text` feature, so it cannot read font files.
    NoTextSupport,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::Unreadable => {
                write!(f, "not a readable TrueType or OpenType font")
            }
            FontError::EmptyFamily => write!(f, "the family name is empty"),
            FontError::BadWeight(w) => {
                write!(f, "weight {w} is not between 1 and 1000")
            }
            FontError::Duplicate { family, weight } => {
                write!(f, "{family} {weight} is already loaded")
            }
            FontError::NoFamilyName => {
                write!(f, "the font file does not name its family")
            }
            FontError::NoTextSupport => {
                write!(f, "this build has no text support")
            }
        }
    }
}

impl std::error::Error for FontError {}

/// The set of fonts available to a scene, looked up by exact family name and weight.
///
/// There is no fallback: a scene that asks for a family and weight that is not in the set fails to
/// load, and so does a label or caption with a character the chosen font has no glyph for.
#[derive(Clone, Default)]
pub struct FontSet {
    faces: Vec<Arc<FontFace>>,
}

impl fmt::Debug for FontSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.list()).finish()
    }
}

impl FontSet {
    /// An empty set.
    pub fn new() -> FontSet {
        FontSet::default()
    }

    /// The fonts shipped with the crate: Poppins at weights 600 (SemiBold) and 800 (ExtraBold).
    ///
    /// Poppins is distributed under the SIL Open Font License 1.1; the licence text is in
    /// `fonts/OFL.txt` and in [`BUNDLED_FONT_LICENCE`].
    #[cfg(feature = "bundled-fonts")]
    pub fn bundled() -> FontSet {
        let faces = [
            (600, &include_bytes!("../fonts/Poppins-SemiBold.ttf")[..]),
            (800, &include_bytes!("../fonts/Poppins-ExtraBold.ttf")[..]),
        ];
        FontSet {
            faces: faces
                .into_iter()
                .map(|(weight, data)| {
                    Arc::new(FontFace {
                        family: "Poppins".to_string(),
                        weight,
                        data: data.to_vec(),
                    })
                })
                .collect(),
        }
    }

    /// Adds a font under the given family name and weight.
    ///
    /// With the `text` feature the bytes are checked to be a readable font.
    pub fn add(&mut self, family: &str, weight: u16, data: Vec<u8>) -> Result<(), FontError> {
        if family.trim().is_empty() {
            return Err(FontError::EmptyFamily);
        }
        if !(1..=1000).contains(&weight) {
            return Err(FontError::BadWeight(weight));
        }
        if self.find(family, weight).is_some() {
            return Err(FontError::Duplicate {
                family: family.to_string(),
                weight,
            });
        }
        #[cfg(feature = "text")]
        if !crate::text::is_font(&data) {
            return Err(FontError::Unreadable);
        }
        self.faces.push(Arc::new(FontFace {
            family: family.to_string(),
            weight,
            data,
        }));
        Ok(())
    }

    /// Adds a font file under the family name and weight the file itself declares, and returns them.
    ///
    /// The family is the typographic family (name id 16) when present, otherwise the family (name
    /// id 1). The weight is the OS/2 weight class.
    #[cfg(feature = "text")]
    pub fn add_file(&mut self, data: Vec<u8>) -> Result<(String, u16), FontError> {
        let (family, weight) = crate::text::family_and_weight(&data)?;
        self.add(&family, weight, data)?;
        Ok((family, weight))
    }

    /// Adds a font file under the family name and weight the file itself declares.
    ///
    /// Always fails in a build without the `text` feature.
    #[cfg(not(feature = "text"))]
    pub fn add_file(&mut self, data: Vec<u8>) -> Result<(String, u16), FontError> {
        let _ = data;
        Err(FontError::NoTextSupport)
    }

    /// Family and weight of every font in the set, in the order they were added.
    pub fn list(&self) -> Vec<(String, u16)> {
        self.faces
            .iter()
            .map(|f| (f.family.clone(), f.weight))
            .collect()
    }

    /// True when the set holds no font.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    pub(crate) fn find(&self, family: &str, weight: u16) -> Option<Arc<FontFace>> {
        self.faces
            .iter()
            .find(|f| f.family == family && f.weight == weight)
            .cloned()
    }
}
