use super::*;

/// Reference-counted immutable string slice shared across styles and semantic kinds.
pub type SharedStr = Arc<str>;

/// 8-bit sRGBA color value used across document styles and layout output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const BLACK: Self = Self::rgb(0x1f, 0x23, 0x28);
    pub const WHITE: Self = Self::rgb(0xff, 0xff, 0xff);
    pub const MUTED: Self = Self::rgb(0x59, 0x63, 0x6e);
    pub const LINK: Self = Self::rgb(0x0b, 0x57, 0xd0);
    pub const INLINE_CODE_BG: Self = Self::rgba(0x9a, 0xa5, 0xb1, 0x35);
}

/// OpenType numeric font weight (for example `400` normal, `700` bold).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FontWeight(pub u16);

impl FontWeight {
    pub const NORMAL: Self = Self(400);
    pub const MEDIUM: Self = Self(500);
    pub const SEMIBOLD: Self = Self(600);
    pub const BOLD: Self = Self(700);
}

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Underline decoration style for inline text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnderlineKind {
    Solid,
    Wavy(RgbaColor),
}

/// Vertical baseline offset mode for inline text runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum BaselineShift {
    #[default]
    Normal,
    Superscript,
    Subscript,
    CustomPt(f32),
}

/// Opaque identifier linking an inline span to a host-managed comment thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommentId(pub u64);

/// Hyperlink destination and optional title attached to an inline text span.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LinkTarget {
    pub href: String,
    pub title: Option<String>,
}

/// Partial inline formatting attributes. `None` inherits from block/named style defaults.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct InlineStyle {
    pub font_family: Option<SharedStr>,
    pub font_size_pt: Option<f32>,
    pub weight: Option<FontWeight>,
    pub italic: Option<bool>,
    pub underline: Option<UnderlineKind>,
    pub strikethrough: Option<bool>,
    pub baseline_shift: Option<BaselineShift>,
    pub color: Option<RgbaColor>,
    pub background: Option<RgbaColor>,
    pub inline_code: Option<bool>,
    pub link: Option<LinkTarget>,
    pub comment_ids: Vec<CommentId>,
}

impl InlineStyle {
    pub fn bold() -> Self {
        Self {
            weight: Some(FontWeight::BOLD),
            ..Self::default()
        }
    }

    pub fn italic() -> Self {
        Self {
            italic: Some(true),
            ..Self::default()
        }
    }

    pub fn code() -> Self {
        Self {
            inline_code: Some(true),
            ..Self::default()
        }
    }

    pub fn with_font_size(mut self, pt: f32) -> Self {
        self.font_size_pt = Some(pt);
        self
    }

    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    pub fn with_italic(mut self, italic: bool) -> Self {
        self.italic = Some(italic);
        self
    }

    pub fn with_underline(mut self, underline: UnderlineKind) -> Self {
        self.underline = Some(underline);
        self
    }

    pub fn with_strikethrough(mut self, strikethrough: bool) -> Self {
        self.strikethrough = Some(strikethrough);
        self
    }

    pub fn with_baseline_shift(mut self, shift: BaselineShift) -> Self {
        self.baseline_shift = Some(shift);
        self
    }

    pub fn with_color(mut self, color: RgbaColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_background(mut self, color: RgbaColor) -> Self {
        self.background = Some(color);
        self
    }

    pub fn with_font_family(mut self, family: impl Into<SharedStr>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    pub fn with_link(mut self, href: impl Into<String>) -> Self {
        self.link = Some(LinkTarget {
            href: href.into(),
            title: None,
        });
        self
    }

    /// Merges `overlay` onto `self`, preferring `Some` values from `overlay`.
    pub fn merge(&self, overlay: &InlineStyle) -> InlineStyle {
        let mut comment_ids = self.comment_ids.clone();
        for id in &overlay.comment_ids {
            if !comment_ids.contains(id) {
                comment_ids.push(*id);
            }
        }
        InlineStyle {
            font_family: overlay
                .font_family
                .clone()
                .or_else(|| self.font_family.clone()),
            font_size_pt: overlay.font_size_pt.or(self.font_size_pt),
            weight: overlay.weight.or(self.weight),
            italic: overlay.italic.or(self.italic),
            underline: overlay.underline.or(self.underline),
            strikethrough: overlay.strikethrough.or(self.strikethrough),
            baseline_shift: overlay.baseline_shift.or(self.baseline_shift),
            color: overlay.color.or(self.color),
            background: overlay.background.or(self.background),
            inline_code: overlay.inline_code.or(self.inline_code),
            link: overlay.link.clone().or_else(|| self.link.clone()),
            comment_ids,
        }
    }

    pub fn resolve(&self, base: &ResolvedTextStyle) -> ResolvedTextStyle {
        let inline_code = self.inline_code.unwrap_or(base.inline_code);
        let base_size = self.font_size_pt.unwrap_or(base.font_size_pt);
        let baseline_shift = self.baseline_shift.unwrap_or(base.baseline_shift);

        let (font_size_pt, baseline_shift_pt) = match baseline_shift {
            BaselineShift::Normal => (base_size, 0.0),
            BaselineShift::Superscript => (base_size * 0.68, base_size * 0.36),
            BaselineShift::Subscript => (base_size * 0.68, -base_size * 0.22),
            BaselineShift::CustomPt(pt) => (base_size, pt),
        };

        let link = self.link.clone().or_else(|| base.link.clone());
        let font_family = self.font_family.clone().unwrap_or_else(|| {
            if inline_code {
                Arc::from("monospace")
            } else {
                base.font_family.clone()
            }
        });

        let color = self.color.unwrap_or_else(|| {
            if link.is_some() {
                RgbaColor::LINK
            } else {
                base.color
            }
        });

        let underline = self.underline.or_else(|| {
            if link.is_some() {
                Some(UnderlineKind::Solid)
            } else {
                base.underline
            }
        });

        let background = self.background.or({
            if inline_code {
                Some(RgbaColor::INLINE_CODE_BG)
            } else {
                base.background
            }
        });

        ResolvedTextStyle {
            font_family,
            font_size_pt: if inline_code {
                font_size_pt * 0.92
            } else {
                font_size_pt
            },
            weight: self.weight.unwrap_or(base.weight),
            italic: self.italic.unwrap_or(base.italic),
            underline,
            strikethrough: self.strikethrough.unwrap_or(base.strikethrough),
            baseline_shift,
            baseline_shift_pt,
            color,
            background,
            inline_code,
            link,
        }
    }

    /// Returns a copy with all visual formatting overrides reset to `None` while preserving
    /// hyperlink targets and comment anchors.
    pub fn cleared_formatting(&self) -> Self {
        Self {
            link: self.link.clone(),
            comment_ids: self.comment_ids.clone(),
            ..Self::default()
        }
    }

    /// Returns whether `mark` is effectively active when `self` resolves over `base`.
    pub fn is_mark_active(&self, mark: MarkKind, base: &ResolvedTextStyle) -> bool {
        self.resolve(base).is_mark_active(mark)
    }

    /// Explicitly enables or disables `mark` on `self`, preserving clean `None` inheritance
    /// whenever the block's `base` style already matches the disabled state.
    pub fn set_mark(&mut self, mark: MarkKind, enabled: bool, base: &ResolvedTextStyle) {
        match mark {
            MarkKind::Bold => {
                self.weight = if enabled {
                    Some(FontWeight::BOLD)
                } else if base.weight >= FontWeight::BOLD {
                    Some(FontWeight::NORMAL)
                } else {
                    None
                };
            }
            MarkKind::Italic => {
                self.italic = if enabled {
                    Some(true)
                } else if base.italic {
                    Some(false)
                } else {
                    None
                };
            }
            MarkKind::Underline => {
                self.underline = if enabled {
                    Some(UnderlineKind::Solid)
                } else {
                    None
                };
            }
            MarkKind::Strikethrough => {
                self.strikethrough = if enabled {
                    Some(true)
                } else if base.strikethrough {
                    Some(false)
                } else {
                    None
                };
            }
            MarkKind::InlineCode => {
                self.inline_code = if enabled {
                    Some(true)
                } else if base.inline_code {
                    Some(false)
                } else {
                    None
                };
            }
            MarkKind::Superscript => {
                self.baseline_shift = if enabled {
                    Some(BaselineShift::Superscript)
                } else if base.baseline_shift == BaselineShift::Superscript {
                    Some(BaselineShift::Normal)
                } else {
                    None
                };
            }
            MarkKind::Subscript => {
                self.baseline_shift = if enabled {
                    Some(BaselineShift::Subscript)
                } else if base.baseline_shift == BaselineShift::Subscript {
                    Some(BaselineShift::Normal)
                } else {
                    None
                };
            }
        }
    }
}

/// Fully resolved typographic style ready for layout and shaping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTextStyle {
    pub font_family: SharedStr,
    pub font_size_pt: f32,
    pub weight: FontWeight,
    pub italic: bool,
    pub underline: Option<UnderlineKind>,
    pub strikethrough: bool,
    pub baseline_shift: BaselineShift,
    pub baseline_shift_pt: f32,
    pub color: RgbaColor,
    pub background: Option<RgbaColor>,
    pub inline_code: bool,
    pub link: Option<LinkTarget>,
}

impl ResolvedTextStyle {
    /// Returns true when `mark` is active in this resolved text style.
    pub fn is_mark_active(&self, mark: MarkKind) -> bool {
        match mark {
            MarkKind::Bold => self.weight >= FontWeight::BOLD,
            MarkKind::Italic => self.italic,
            MarkKind::Underline => self.underline.is_some(),
            MarkKind::Strikethrough => self.strikethrough,
            MarkKind::InlineCode => self.inline_code,
            MarkKind::Superscript => self.baseline_shift == BaselineShift::Superscript,
            MarkKind::Subscript => self.baseline_shift == BaselineShift::Subscript,
        }
    }
}

impl Default for ResolvedTextStyle {
    fn default() -> Self {
        Self {
            font_family: Arc::from(".SystemUIFont"),
            font_size_pt: 11.0,
            weight: FontWeight::NORMAL,
            italic: false,
            underline: None,
            strikethrough: false,
            baseline_shift: BaselineShift::Normal,
            baseline_shift_pt: 0.0,
            color: RgbaColor::BLACK,
            background: None,
            inline_code: false,
            link: None,
        }
    }
}
