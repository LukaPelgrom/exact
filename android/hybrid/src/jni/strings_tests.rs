use super::*;

#[test]
fn java_strings_use_utf16_string_operations() {
    extern "C" fn string_length(_: JNIEnv, _: JString) -> JSize {
        3
    }
    extern "C" fn wrong_object_kind(_: JNIEnv, _: JArray) -> JSize {
        -1
    }
    extern "C" fn pending(_: JNIEnv) -> JBoolean {
        0
    }
    extern "C" fn region(_: JNIEnv, text: JString, start: JSize, len: JSize, out: *mut u16) {
        unsafe {
            ptr::copy_nonoverlapping(text.cast::<u16>().add(start as usize), out, len as usize)
        }
    }

    let mut table = [ptr::null::<c_void>(); 229];
    table[164] = string_length as *const c_void;
    table[171] = wrong_object_kind as *const c_void;
    table[220] = region as *const c_void;
    table[228] = pending as *const c_void;
    let units = [0x0000u16, 0xd83d, 0xde80];
    let actual =
        unsafe { try_read_jstring_utf16(&table.as_ptr(), units.as_ptr().cast_mut().cast()) };
    assert_eq!(actual.as_deref(), Some("\0🚀"));
}

#[test]
fn take_delta_rolls_back_flight_loan_when_new_byte_array_returns_null() {
    extern "C" fn null_byte_array(_: JNIEnv, _: JSize) -> JByteArray {
        ptr::null_mut()
    }
    extern "C" fn non_null_byte_array(_: JNIEnv, _: JSize) -> JByteArray {
        0x1000usize as JByteArray
    }
    extern "C" fn noop_set_region(_: JNIEnv, _: JByteArray, _: JSize, _: JSize, _: *const JByte) {}

    let plan = contract::compile("component App\n  view\n    text \"Hi\"\n")
        .unwrap()
        .encode();
    let mut session = Session::boot(
        &plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        crate::FixedMeasure,
    )
    .unwrap();
    let handle = (&mut session as *mut Session) as JLong;

    // 1. Simulated JNI NewByteArray OOM returning null must roll back the loan
    //    so subsequent takes are not withheld forever.
    let mut oom_table = [ptr::null::<c_void>(); 229];
    oom_table[176] = null_byte_array as *const c_void;
    oom_table[208] = noop_set_region as *const c_void;
    let first = unsafe {
        Java_exact_android_Native_takeDelta(&oom_table.as_ptr(), ptr::null_mut(), handle)
    };
    assert!(first.is_null());
    assert_eq!(
        session.flight_state(),
        crate::FlightState::Idle,
        "failed NewByteArray must roll back the in-flight loan"
    );
    assert!(session.has_pending_revision());

    // 2. The next JNI takeDelta with a working NewByteArray succeeds and loans the frame.
    let mut ok_table = [ptr::null::<c_void>(); 229];
    ok_table[176] = non_null_byte_array as *const c_void;
    ok_table[208] = noop_set_region as *const c_void;
    let second =
        unsafe { Java_exact_android_Native_takeDelta(&ok_table.as_ptr(), ptr::null_mut(), handle) };
    assert!(!second.is_null());
    assert!(session.flight_state().is_in_flight());
}
