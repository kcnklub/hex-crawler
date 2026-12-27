//! Loads what the title screen does not draw, the unit art and then the board, while the menu is
//! already up. In the browser both are downloads, many times bigger than the rest of the game.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use macroquad::Error;

use crate::board_model::BoardModel;
use crate::render::Art;

type Job<T> = Pin<Box<dyn Future<Output = T>>>;

enum Step {
    Art(Job<Art>),
    Board(Job<Result<BoardModel, Error>>),
    Ready(Box<BoardModel>),
    Failed,
}

pub struct Loading {
    /// Empty until it has loaded, so every unit draws as a card in its roster colour.
    art: Art,
    step: Step,
}

impl Loading {
    pub fn start() -> Loading {
        Loading {
            art: Art::default(),
            step: Step::Art(Box::pin(Art::load())),
        }
    }

    /// Carries on loading. Call it once a frame.
    pub fn update(&mut self) {
        match &mut self.step {
            Step::Art(job) => {
                if let Some(art) = poll_once(job) {
                    self.art = art;
                    self.load_board();
                }
            }
            Step::Board(job) => match poll_once(job) {
                Some(Ok(board)) => self.step = Step::Ready(Box::new(board)),
                Some(Err(err)) => {
                    eprintln!("the board did not load: {err}");
                    self.step = Step::Failed;
                }
                None => {}
            },
            Step::Ready(_) | Step::Failed => {}
        }
    }

    fn load_board(&mut self) {
        self.step = Step::Board(Box::pin(BoardModel::load()));
    }

    /// Starts on the board again if it failed to load.
    pub fn retry(&mut self) {
        if self.failed() {
            self.load_board();
        }
    }

    pub fn failed(&self) -> bool {
        matches!(self.step, Step::Failed)
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.step, Step::Ready(_))
    }

    pub fn art(&self) -> &Art {
        &self.art
    }

    /// What a table draws with, once all of it has loaded.
    pub fn ready(&mut self) -> Option<(&Art, &mut BoardModel)> {
        match &mut self.step {
            Step::Ready(board) => Some((&self.art, board)),
            _ => None,
        }
    }
}

/// macroquad's futures never wake anyone; they expect to be polled every frame.
fn poll_once<T>(job: &mut Job<T>) -> Option<T> {
    match job.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

/// Runs every job at the same time, so downloads do not wait for each other. Results keep the
/// order of the jobs.
pub async fn all<T>(jobs: impl IntoIterator<Item = impl Future<Output = T>>) -> Vec<T> {
    let mut jobs: Vec<_> = jobs.into_iter().map(|job| (Box::pin(job), None)).collect();
    poll_fn(|context| {
        for (job, result) in &mut jobs {
            if result.is_none()
                && let Poll::Ready(value) = job.as_mut().poll(context)
            {
                *result = Some(value);
            }
        }
        match jobs.iter().all(|(_, result)| result.is_some()) {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    })
    .await;
    jobs.into_iter().filter_map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::pin::pin;

    use super::*;

    /// Finishes with `name` on its poll number `polls`, and notes when it started and ended.
    async fn job(name: char, polls: usize, seen: &RefCell<String>) -> char {
        seen.borrow_mut().push(name);
        let mut left = polls;
        poll_fn(|_| {
            left -= 1;
            if left == 0 {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        seen.borrow_mut().push(name.to_ascii_uppercase());
        name
    }

    #[test]
    fn all_starts_every_job_at_once_and_keeps_their_order() {
        let seen = RefCell::new(String::new());
        let mut together = pin!(all([
            job('a', 3, &seen),
            job('b', 1, &seen),
            job('c', 2, &seen),
        ]));
        let mut context = Context::from_waker(Waker::noop());
        assert!(together.as_mut().poll(&mut context).is_pending());
        assert_eq!(*seen.borrow(), "abBc");
        assert!(together.as_mut().poll(&mut context).is_pending());
        assert_eq!(
            together.as_mut().poll(&mut context),
            Poll::Ready(vec!['a', 'b', 'c'])
        );
        assert_eq!(*seen.borrow(), "abBcCA");
    }
}
