//! The steps web-play takes on the page, such as `click:640,400` or `shot:menu`, and how each is
//! written on the command line.

use std::str::FromStr;

pub type Point = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Click(Point),
    Drag { from: Point, to: Point },
    RightDrag { from: Point, to: Point },
    Pinch { center: Point, from: f64, to: f64 },
    Move(Point),
    Type(String),
    Key(String),
    Wait(u64),
    Shot(String),
}

pub const STEPS: &str = "\
steps, in page pixels from the top left:
  click:X,Y               click, or tap with --touch
  drag:X1,Y1,X2,Y2        left-drag, or drag one finger with --touch
  right-drag:X1,Y1,X2,Y2  right-drag, which orbits the camera (mouse only)
  pinch:X,Y,FROM,TO       two fingers around X,Y, from FROM to TO pixels apart (--touch only)
  move:X,Y                move the mouse without clicking (mouse only)
  type:TEXT               type letters and digits
  key:NAME                press Enter, Escape, Backspace, Tab, Space, Home or an arrow (Left, Up...)
  wait:MS                 let the game run
  shot:NAME               save NAME.png";

impl Step {
    /// Whether the step works with the kind of pointer the page has.
    pub fn works_with_touch(&self, touch: bool) -> bool {
        match self {
            Step::Pinch { .. } => touch,
            Step::RightDrag { .. } | Step::Move(_) => !touch,
            _ => true,
        }
    }
}

fn numbers<const N: usize>(s: &str) -> Option<[f64; N]> {
    let numbers: Vec<f64> = s
        .split(',')
        .map(|n| n.trim().parse().ok().filter(|n: &f64| n.is_finite()))
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
}

impl FromStr for Step {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("cannot read the step \"{s}\"");
        let (name, value) = s.split_once(':').ok_or_else(bad)?;
        let point = || numbers(value).map(|[x, y]| (x, y));
        let line = || numbers(value).map(|[x1, y1, x2, y2]| ((x1, y1), (x2, y2)));
        let step = match name {
            "click" => point().map(Step::Click),
            "drag" => line().map(|(from, to)| Step::Drag { from, to }),
            "right-drag" => line().map(|(from, to)| Step::RightDrag { from, to }),
            "pinch" => numbers(value).map(|[x, y, from, to]| Step::Pinch {
                center: (x, y),
                from,
                to,
            }),
            "move" => point().map(Step::Move),
            "type" => (!value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric()))
                .then(|| Step::Type(value.to_string())),
            "key" => crate::page::key_code(value).map(|_| Step::Key(value.to_string())),
            "wait" => value.parse().ok().map(Step::Wait),
            // The name becomes a file name, so it stays inside the output folder.
            "shot" => (!value.is_empty()
                && (value.chars()).all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .then(|| Step::Shot(value.to_string())),
            _ => None,
        };
        step.ok_or_else(bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_read_their_points_and_names() {
        assert_eq!("click:640, 400".parse(), Ok(Step::Click((640.0, 400.0))));
        assert_eq!(
            "drag:1,2,3,4".parse(),
            Ok(Step::Drag {
                from: (1.0, 2.0),
                to: (3.0, 4.0)
            })
        );
        assert_eq!("wait:250".parse(), Ok(Step::Wait(250)));
        assert_eq!("shot:end-1".parse(), Ok(Step::Shot("end-1".into())));
        assert_eq!("key:Enter".parse(), Ok(Step::Key("Enter".into())));
    }

    #[test]
    fn malformed_steps_are_refused() {
        for bad in [
            "click",
            "click:1",
            "click:1,2,3",
            "click:NaN,1",
            "wait:-1",
            "shot:",
            "shot:../x",
            "key:Banana",
            "type:a b",
            "tap:1,2",
        ] {
            assert!(bad.parse::<Step>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_pinch_needs_fingers_and_a_right_drag_needs_a_mouse() {
        let pinch: Step = "pinch:1,2,3,4".parse().unwrap();
        let orbit: Step = "right-drag:1,2,3,4".parse().unwrap();
        assert!(pinch.works_with_touch(true) && !pinch.works_with_touch(false));
        assert!(orbit.works_with_touch(false) && !orbit.works_with_touch(true));
    }
}
