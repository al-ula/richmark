#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayUnit {
    Pt,
    Px,
    In,
    Cm,
    Mm,
}

impl DisplayUnit {
    pub const ALL: [Self; 5] = [Self::Pt, Self::Px, Self::In, Self::Cm, Self::Mm];

    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Pt => "pt",
            Self::Px => "px",
            Self::In => "in",
            Self::Cm => "cm",
            Self::Mm => "mm",
        }
    }

    pub fn convert_from_pt(self, pt: f32) -> f32 {
        match self {
            Self::Pt => pt,
            Self::Px => pt * (4.0 / 3.0),
            Self::In => pt / 72.0,
            Self::Cm => pt * 2.54 / 72.0,
            Self::Mm => pt * 25.4 / 72.0,
        }
    }

    pub fn to_pt(self, value: f32) -> f32 {
        match self {
            Self::Pt => value,
            Self::Px => value * 0.75,
            Self::In => value * 72.0,
            Self::Cm => value * 72.0 / 2.54,
            Self::Mm => value * 72.0 / 25.4,
        }
    }

    pub fn format_value(self, pt: f32) -> String {
        let converted = self.convert_from_pt(pt);
        match self {
            Self::Pt | Self::Px => format!("{converted:.0}{}", self.suffix()),
            Self::In | Self::Cm => format!("{converted:.2}{}", self.suffix()),
            Self::Mm => format!("{converted:.1}{}", self.suffix()),
        }
    }

    pub fn margin_step_pt(self) -> f32 {
        match self {
            Self::Pt => self.to_pt(6.0),
            Self::Px => self.to_pt(8.0),
            Self::In => self.to_pt(0.1),
            Self::Cm => self.to_pt(0.25),
            Self::Mm => self.to_pt(2.0),
        }
    }

    pub const fn margin_step_label(self) -> &'static str {
        match self {
            Self::Pt => "6pt",
            Self::Px => "8px",
            Self::In => "0.1in",
            Self::Cm => "0.25cm",
            Self::Mm => "2mm",
        }
    }

    pub fn font_size_step_pt(self) -> f32 {
        match self {
            Self::Px => self.to_pt(1.0),
            _ => 1.0,
        }
    }
}
