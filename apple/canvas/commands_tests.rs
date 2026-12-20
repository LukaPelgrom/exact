use super::*;
use list::Writer;

#[test]
fn canvas_streaming_checks_structure_before_replay_and_preserves_operands() {
    let mut writer = Writer::new();
    writer.op(Op::Save, &[]);
    writer.op(Op::MoveTo, &[1., 2.]);
    let mut bytes = writer.finish();
    let unsupported = validate_list(&bytes).unwrap_err();
    assert!(unsupported.contains("refuses Save"));
    bytes.pop();
    let malformed = list::records(&bytes).err().unwrap().to_string();
    assert_eq!(validate_list(&bytes).unwrap_err(), malformed);
    assert_eq!(lower(&[bytes]).err().unwrap(), malformed);

    let mut writer = Writer::new();
    let curve = [1., 2., 3., 4., 5., 6.];
    writer.op(Op::CubicTo, &curve);
    writer.op(Op::MoveTo, &[7., 8.]);
    let commands = lower(&[writer.finish()]).unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0].op, Op::CubicTo as u32);
    assert_eq!(commands[0].operands, curve);
    assert_eq!(commands[1].op, Op::MoveTo as u32);
    assert_eq!(commands[1].operands, [7., 8., 0., 0., 0., 0.]);
}
