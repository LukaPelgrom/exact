use exact_canvas::list::{self, Op};

macro_rules! replay_ops {
    ($($op:ident),+ $(,)?) => {
        pub const REPLAY: &[Op] = &[$(Op::$op),+];

        fn is_replay(op: Op) -> bool {
            matches!(op, $(Op::$op)|+)
        }
    };
}

replay_ops! {
    SetTransform,
    FillColor,
    StrokeColor,
    LineWidth,
    BeginPath,
    MoveTo,
    LineTo,
    QuadTo,
    CubicTo,
    ClosePath,
    Fill,
    Stroke,
    FillRect,
    StrokeRect,
    ClearRect,
}

fn operands(record: list::Record<'_>) -> Result<[f64; 6], String> {
    use Op::*;
    let op = record.op;
    let err = |why| Err(format!("UIKit Canvas refuses {}: {why}", op.name()));
    if !is_replay(op) || record.len() > 6 {
        return err("record only supported Canvas 2D commands");
    }
    let mut ops = [0.0; 6];
    for (slot, value) in ops.iter_mut().zip(record.operands()) {
        if !value.is_finite() {
            return err("record finite operands");
        }
        *slot = value;
    }
    match op {
        SetTransform => {
            let [a, b, c, d, x, y] = ops;
            let det = a * d - b * c;
            let inv = [d, -b, -c, a, c * y - d * x, b * x - a * y];
            if !det.is_finite() || !inv.iter().all(|v| (*v / det).is_finite()) {
                return err("record an invertible matrix");
            }
        }
        FillColor | StrokeColor
            if !ops[..3].iter().all(|v| (0.0..=255.0).contains(v))
                || !(0.0..=1.0).contains(&ops[3]) =>
        {
            return err("record an sRGB color with channels in 0–255 and alpha in 0–1");
        }
        LineWidth if ops[0] <= 0.0 => return err("record a positive line width"),
        Fill if !matches!(ops[0], 0.0 | 1.0) => {
            return err("record a nonzero or evenodd fill rule")
        }
        _ => {}
    }
    Ok(ops)
}

pub fn for_each_validated(bytes: &[u8], mut f: impl FnMut(Op, [f64; 6])) -> Result<(), String> {
    if bytes.len() > list::SEAL_BYTES {
        return Err("UIKit Canvas list exceeds one recording; supply a sealed list".into());
    }
    // A malformed list takes precedence over a command the host cannot replay.
    let mut replay = Ok(());
    list::each(bytes, |record| {
        if replay.is_ok() {
            let op = record.op;
            replay = operands(record).map(|args| f(op, args));
        }
        Ok(())
    })
    .map_err(|error| error.to_string())?;
    replay
}

pub fn validate_list(bytes: &[u8]) -> Result<(), String> {
    for_each_validated(bytes, |_, _| {})
}

#[repr(C)]
pub struct Command {
    pub op: u32,
    pub operands: [f64; 6],
}

pub fn lower(bytes: &[Vec<u8>]) -> Result<Vec<Command>, String> {
    // A line segment uses an eight-byte header and two coordinates.
    let capacity = bytes.iter().map(|b| b.len() / 24).sum::<usize>();
    let mut commands = Vec::with_capacity(capacity.min(list::SEAL_BYTES / 24));
    for list in bytes {
        for_each_validated(list, |op, operands| {
            commands.push(Command {
                op: op as u32,
                operands,
            });
        })?;
    }
    Ok(commands)
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
