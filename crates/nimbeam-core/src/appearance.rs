use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub light_theme: String,
    pub dark_theme: String,
    pub colors: Colors,
    pub interface_font: String,
    pub text_font: String,
    pub code_font: String,
    pub interface_size: u64,
    pub code_size: u64,
    pub line_height: f64,
    pub sidebar_width: u64,
    pub column_width: u64,
    pub corner_radius: f64,
    pub density: String,
    pub reduce_motion: ReduceMotion,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            light_theme: "Nimbeam".into(),
            dark_theme: "Nimbeam".into(),
            colors: Default::default(),
            interface_font: Default::default(),
            text_font: Default::default(),
            code_font: Default::default(),
            interface_size: 13,
            code_size: 13,
            line_height: 1.0,
            sidebar_width: 232,
            column_width: 720,
            corner_radius: 1.0,
            density: "normal".into(),
            reduce_motion: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Colors {
    pub light: HashMap<String, String>,
    pub dark: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, Default)]
pub enum ReduceMotion {
    #[default]
    System,
    On,
    Off,
}

impl serde::Serialize for ReduceMotion {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::System => s.serialize_str("system"),
            _ => s.serialize_bool(*self == Self::On),
        }
    }
}

impl<'de> serde::Deserialize<'de> for ReduceMotion {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(_) => Ok(Self::System),
            serde_json::Value::Bool(on) => Ok(if on { Self::On } else { Self::Off }),
            _ => Err(serde::de::Error::custom("expected a string or boolean")),
        }
    }
}
