//! Waiting list of tracks.

use std::collections::VecDeque;
use std::sync::Arc;

use rand::seq::SliceRandom;

use crate::youtube::Info;

pub const MAX_QUEUE: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    /// Stored lookup result, so that playback can start without asking YouTube again.
    pub info: Option<Arc<Info>>,
}

#[derive(Default)]
pub struct Queue {
    tracks: VecDeque<Track>,
}

impl Queue {
    /// Appends as many tracks as fit and returns how many were added.
    pub fn extend(&mut self, tracks: impl IntoIterator<Item = Track>) -> usize {
        let before = self.tracks.len();
        let free = MAX_QUEUE.saturating_sub(before);
        self.tracks.extend(tracks.into_iter().take(free));
        self.tracks.len() - before
    }

    pub fn pop(&mut self) -> Option<Track> {
        self.tracks.pop_front()
    }

    /// Removes by the 1-based number shown to users.
    pub fn remove(&mut self, number: usize) -> Option<Track> {
        self.tracks.remove(number.checked_sub(1)?)
    }

    pub fn shuffle(&mut self) {
        self.tracks.make_contiguous().shuffle(&mut rand::rng());
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn front(&self) -> Option<&Track> {
        self.tracks.front()
    }

    /// Attaches a lookup result to the next track, if that is still the same video.
    pub fn prepare(&mut self, id: &str, info: Arc<Info>) {
        if let Some(track) = self.tracks.front_mut().filter(|t| t.id == id) {
            track.info = Some(info);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(n: usize) -> Track {
        Track {
            id: n.to_string(),
            title: n.to_string(),
            info: None,
        }
    }

    #[test]
    fn keeps_order_and_limit() {
        let mut queue = Queue::default();
        assert_eq!(queue.extend((0..MAX_QUEUE + 5).map(track)), MAX_QUEUE);
        assert_eq!(queue.extend([track(1)]), 0);
        assert_eq!(queue.pop(), Some(track(0)));
    }

    #[test]
    fn removes_by_display_number() {
        let mut queue = Queue::default();
        queue.extend((0..3).map(track));
        assert_eq!(queue.remove(0), None);
        assert_eq!(queue.remove(2), Some(track(1)));
        assert_eq!(queue.remove(3), None);
        assert_eq!(queue.len(), 2);
    }
}
