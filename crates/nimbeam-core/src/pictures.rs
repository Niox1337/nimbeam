use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Pictures {
    pub background: String,
    pub background_dark: String,
    pub background_fit: String,
    pub background_opacity: f64,
    pub background_blur: f64,
    pub background_area: String,
    pub welcome: String,
    pub welcome_text: String,
    pub agents: HashMap<String, String>,
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            background: Default::default(),
            background_dark: Default::default(),
            background_fit: "cover".into(),
            background_opacity: 0.12,
            background_blur: Default::default(),
            background_area: "conversation".into(),
            welcome: Default::default(),
            welcome_text: Default::default(),
            agents: Default::default(),
        }
    }
}

impl Pictures {
    pub fn backdrop(&self, dark: bool) -> &str {
        if dark && !self.background_dark.is_empty() {
            &self.background_dark
        } else {
            &self.background
        }
    }

    pub fn fit(&self) -> &str {
        match self.background_fit.as_str() {
            s @ ("contain" | "tile" | "center") => s,
            _ => "cover",
        }
    }

    pub fn opacity(&self) -> f64 {
        if self.background_opacity.is_finite() {
            self.background_opacity.clamp(0.0, 1.0)
        } else {
            0.12
        }
    }

    pub fn blur(&self) -> f64 {
        if self.background_blur.is_finite() {
            self.background_blur.clamp(0.0, 100.0)
        } else {
            0.0
        }
    }
}
