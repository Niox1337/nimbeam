use super::*;
use std::ops::Range;

/// Words that are being spoken into the prompt.
#[derive(Default)]
pub struct Voice {
    /// Where the words of the unfinished sentence stand in the prompt.
    words: Range<usize>,
    /// Whether the last words ended a sentence.
    paused: bool,
}

/// Starts or stops listening.
pub fn speak(s: &mut State) {
    s.composer.dismiss();
    s.composer.voice = match s.composer.voice.take() {
        Some(_) => None,
        None => Some(Voice {
            words: s.composer.selection.clone(),
            paused: false,
        }),
    }
}

/// Whether `new` is a later version of `old` instead of the next sentence.
fn continues(old: &str, new: &str) -> bool {
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    let shorter = old.chars().count().min(new.chars().count());
    same.count() * 2 >= shorter
}

fn spaced(before: &str, words: &str) -> bool {
    let wide = |c: char| c > '\u{2e80}';
    let (Some(a), Some(b)) = (before.chars().last(), words.chars().next()) else {
        return false;
    };
    !a.is_whitespace() && !wide(a) && !wide(b)
}

pub fn hear(s: &mut State, news: Heard) {
    let Some(mut voice) = s.composer.voice.take() else {
        return;
    };
    let (words, over) = match news {
        Heard::Words(words, over) => (words, over),
        Heard::Denied => {
            s.notice =
                t!("Allow the microphone and speech recognition in the system settings.").into();
            return;
        }
        Heard::Unavailable => {
            if voice.words.is_empty() {
                s.notice = t!("Speech recognition is not available.").into()
            }
            return;
        }
    };
    let field = &s.composer.field;
    let Some(old) = field.get(voice.words.clone()) else {
        return;
    };
    if voice.paused && !continues(old.trim_start(), &words) {
        voice.words.start = voice.words.end
    }
    if !words.is_empty() {
        let space = spaced(&field[..voice.words.start], &words);
        let text = if space { format!(" {words}") } else { words };
        s.composer.replace(voice.words.clone(), &text);
        voice.words.end = voice.words.start + text.len()
    }
    voice.paused = over;
    s.composer.voice = Some(voice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_words_keep_the_text_around_them() {
        let mut s = State::default();
        s.composer.field = "Fix now".into();
        s.composer.selection = 3..3;
        speak(&mut s);
        for (words, over) in [
            ("the", false),
            ("the parser", true),
            ("and", false),
            ("and test", true),
        ] {
            hear(&mut s, Heard::Words(words.into(), over));
        }
        assert_eq!(s.composer.field, "Fix the parser and test now");
        s.composer.edited();
        hear(&mut s, Heard::Words("late".into(), false));
        assert_eq!(s.composer.field, "Fix the parser and test now");
    }
}
