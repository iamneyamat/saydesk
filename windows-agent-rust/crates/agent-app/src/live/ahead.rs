//! Listens along on this PC while the user talks. Google writes down a
//! sentence only when it is over; the small speech model on this PC, if
//! the user downloaded one, reads the first words sooner. They are used
//! for one thing only: to begin opening what will be needed.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;

/// Words need at least this much sound.
const FIRST: usize = 16_000 * 12 / 10;
/// Then look again after so much more.
const MORE: usize = 16_000 * 7 / 10;
/// Whoever talks longer than this is not opening something first.
const LAST: usize = 16_000 * 8;

/// Turns sound into words, or gives up.
pub type Listener = Arc<dyn Fn(Vec<i16>) -> Option<String> + Send + Sync>;

pub struct Ahead {
    ask: SyncSender<(u32, Vec<i16>)>,
    said: Receiver<(u32, String)>,
    sentence: u32,
    sound: Vec<i16>,
    asked_at: usize,
}

impl Ahead {
    pub fn new(listener: Listener) -> Self {
        // One at a time: while one is read, nothing waits behind it.
        let (ask, asked) = sync_channel::<(u32, Vec<i16>)>(0);
        let (tell, said) = sync_channel(4);
        std::thread::spawn(move || {
            for (sentence, sound) in asked {
                if let Some(words) = listener(sound) {
                    if tell.send((sentence, words)).is_err() {
                        break;
                    }
                }
            }
        });
        Self { ask, said, sentence: 0, sound: Vec::new(), asked_at: 0 }
    }

    /// A new sentence begins: what is still being read is out of date.
    pub fn begin(&mut self) {
        self.sentence += 1;
        self.sound.clear();
        self.asked_at = 0;
    }

    pub fn hear(&mut self, sound: &[i16]) {
        if self.sound.len() > LAST {
            return;
        }
        self.sound.extend_from_slice(sound);
        if self.sound.len() >= FIRST.max(self.asked_at + MORE)
            && self.ask.try_send((self.sentence, self.sound.clone())).is_ok()
        {
            self.asked_at = self.sound.len();
        }
    }

    /// The words of this sentence so far, when there are new ones.
    pub fn words(&self) -> Option<String> {
        self.said.try_iter().filter(|(sentence, _)| *sentence == self.sentence).last().map(|(_, words)| words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn reads_the_words_so_far_but_not_those_of_the_last_sentence() {
        let mut ahead = Ahead::new(Arc::new(|sound: Vec<i16>| {
            std::thread::sleep(Duration::from_millis(30));
            Some(format!("{} tenths", sound.len() / 1_600))
        }));
        std::thread::sleep(Duration::from_millis(50));
        ahead.begin();
        ahead.hear(&[1; 1_600 * 10]);
        assert_eq!(ahead.words(), None, "too short to read");
        ahead.hear(&[1; 1_600 * 3]);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(ahead.words().as_deref(), Some("13 tenths"));
        ahead.hear(&[1; 1_600 * 8]);
        ahead.begin();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(ahead.words(), None, "that was the sentence before");
    }
}
