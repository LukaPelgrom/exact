use crate::api::{Op, TestOrientation};
use exact_engine_api::{Arrival, SafeAreaInsets, SegmentRect, Verdict, Viewport, ViewportFold};

pub(crate) enum Between {
    Call {
        op: Op,
        edit: Option<String>,
        source: Option<SourceEdit>,
    },
    Resize(Op, Option<Arrival>),
    ResetPresentation,
}

pub(crate) enum SourceEdit {
    Declaration(exact_session_host::selection::Place),
    Argument(crate::api::EditPlace, String),
}

impl Between {
    pub(crate) fn call(&self) -> Option<&Op> {
        match self {
            Self::Call { op, .. } | Self::Resize(op, _) => Some(op),
            Self::ResetPresentation => None,
        }
    }

    pub(super) fn edit(&self) -> Option<&str> {
        match self {
            Self::Call { edit, .. } => edit.as_deref(),
            Self::Resize(..) | Self::ResetPresentation => None,
        }
    }
}

pub(super) fn resize(
    engine: &mut (impl crate::Carries + crate::Resolved),
    op: &Op,
    at: Option<Arrival>,
) -> (Verdict, Option<Arrival>) {
    match *op {
        Op::Resize(size) => engine.resize_recorded(size, at),
        Op::TestViewport(size, edges, folded, hinge, orientation) => {
            let mut sample = engine.read_engine().viewport_sample();
            if !folded && edges.is_none() && sample.fold.posture == 0 {
                return engine.resize_recorded(size, at);
            }
            sample.width = size.width;
            sample.height = size.height;
            sample.font = size.font;
            if let Some([top, right, bottom, left]) = edges {
                sample.safe_area = SafeAreaInsets {
                    top,
                    right,
                    bottom,
                    left,
                };
            }
            sample.fold = if folded {
                duo_fold(size, hinge, orientation)
            } else {
                ViewportFold::continuous()
            };
            // An unread inset or fold may commit without publishing a scene.
            match engine.test_viewport(sample) {
                Verdict::Idle => (Verdict::Accepted, None),
                verdict => (verdict, None),
            }
        }
        _ => unreachable!("a viewport record"),
    }
}

fn duo_fold(size: Viewport, hinge: Option<[f32; 2]>, orientation: TestOrientation) -> ViewportFold {
    let (w, h) = (size.width, size.height);
    let [start, gap] = hinge.unwrap_or([w.max(h) / 2., 0.]);
    let end = start + gap;
    let mut fold = ViewportFold {
        posture: 1,
        separating: true,
        segment_count: 2,
        ..ViewportFold::continuous()
    };
    if orientation.columns(size) {
        fold.cols = 2;
        fold.hinge_x = start;
        fold.hinge_w = gap;
        fold.segments[0] = SegmentRect::new(0., 0., start, h);
        fold.segments[1] = SegmentRect::new(end, 0., w - end, h);
    } else {
        fold.rows = 2;
        fold.hinge_y = start;
        fold.hinge_h = gap;
        fold.segments[0] = SegmentRect::new(0., 0., w, start);
        fold.segments[1] = SegmentRect::new(0., end, w, h - end);
    }
    fold
}
