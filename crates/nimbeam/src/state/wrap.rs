use cpui::{Font, FontSystem, TextDirection};
use unicode_segmentation::UnicodeSegmentation;
pub struct PromptRow {
    pub from: usize,
    pub xs: Vec<f32>,
}
impl PromptRow {
    pub fn end(&self) -> usize {
        self.from + self.xs.len().saturating_sub(1)
    }
    pub fn x(&self, at: usize) -> f32 {
        self.xs[at.clamp(self.from, self.end()) - self.from].round()
    }
    pub fn hit(&self, text: &str, x: f32) -> usize {
        let mut best = self.from;
        for (i, g) in text.grapheme_indices(true) {
            let at = self.from + i + g.len();
            if at > self.end() {
                break;
            }
            if (self.x(at) - x).abs() < (self.x(best) - x).abs() {
                best = at
            }
        }
        best
    }
}
pub fn file_metrics(fonts: &FontSystem, text: &str, font: Font, cell: f32) -> Vec<f32> {
    if cell > 0. && text.is_ascii() && !text.contains('\t') {
        return (0..=text.len()).map(|i| i as f32 * cell).collect();
    }
    let mut xs = vec![0.; text.len() + 1];
    fonts.clusters(font, text, TextDirection::Ltr, |c| {
        let l = c.x;
        let r = c.x + c.width;
        let (a, b) = if c.rtl { (r, l) } else { (l, r) };
        let n = c.range.len();
        if n > 0 {
            for (i, v) in xs[c.range.start..=c.range.end].iter_mut().enumerate() {
                *v = a + (b - a) * (i as f32 / n as f32)
            }
        }
    });
    xs
}
