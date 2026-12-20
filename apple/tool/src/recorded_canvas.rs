//! Lower a recorded Canvas 2D list into typed commands for the selected UIKit renderer.
use exact_canvas::list::Op;

#[allow(dead_code)]
#[path = "../../canvas/commands.rs"]
pub(crate) mod replay;

/// Refuse a malformed or unsupported list before generating Swift commands.
pub fn commands(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    replay::for_each_validated(bytes, |op, args| out.push(command(op, args)))?;
    Ok(out)
}

fn command(op: Op, args: [f64; 6]) -> String {
    use Op::*;
    let at = |i| format!("{:?}", args[i]);
    let point = |i| format!("CGPoint(x: {}, y: {})", at(i), at(i + 1));
    let rect = || {
        format!(
            "CGRect(x: {}, y: {}, width: {}, height: {})",
            at(0),
            at(1),
            at(2),
            at(3)
        )
    };
    match op {
        SetTransform => {
            let [a, b, c, d, x, y] = args;
            format!(".setTransform(CGAffineTransform(a: {a:?}, b: {b:?}, c: {c:?}, d: {d:?}, tx: {x:?}, ty: {y:?}))")
        }
        FillColor | StrokeColor => {
            let [r, g, b, a, ..] = args;
            let method = if op == FillColor {
                "fillColor"
            } else {
                "strokeColor"
            };
            let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
            format!(".{method}(CGColor(srgbRed: {r:?}, green: {g:?}, blue: {b:?}, alpha: {a:?}))")
        }
        LineWidth => format!(".lineWidth({})", at(0)),
        BeginPath => ".beginPath".into(),
        MoveTo => format!(".move({})", point(0)),
        LineTo => format!(".line({})", point(0)),
        QuadTo => format!(".quad(control: {}, end: {})", point(0), point(2)),
        CubicTo => format!(
            ".cubic(first: {}, second: {}, end: {})",
            point(0),
            point(2),
            point(4)
        ),
        ClosePath => ".closePath".into(),
        Fill if args[0] == 0.0 => ".fill(.winding)".into(),
        Fill => ".fill(.evenOdd)".into(),
        Stroke => ".stroke".into(),
        FillRect => format!(".fillRect({})", rect()),
        StrokeRect => format!(".strokeRect({})", rect()),
        ClearRect => format!(".clearRect({})", rect()),
        _ => unreachable!("format only validated UIKit replay commands"),
    }
}

/// The ordinary scene publisher cannot yet supply a drawing for these nodes.
pub fn check_plan(plan: &exact_plan::Plan) -> Result<(), String> {
    if exact_scene::Kind::Canvas.presented(exact_scene::Host::Uikit) {
        return Ok(());
    }
    let refusals = plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.node_type == exact_schema::NodeType::Canvas as u8)
        .map(|(site, node)| match node.surface {
            Some(surface) => {
                let name = plan.str(plan.surface(surface).name);
                format!("surface `{name}` on plan node {site}")
            }
            None => format!("without a surface on plan node {site}"),
        })
        .collect::<Vec<_>>();
    if refusals.is_empty() {
        return Ok(());
    }
    Err(format!(
        "UIKit cannot present Canvas {}. Remove these nodes or use a host that presents their surfaces.",
        refusals.join(", ")
    ))
}
