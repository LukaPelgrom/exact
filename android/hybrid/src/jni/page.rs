use super::{JBoolean, JClass, JLong, JNIEnv};
use crate::Session;

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_PageNative_set(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    now_ms: JLong,
    focused: JBoolean,
    hidden: JBoolean,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.set_window_visibility(focused != 0, hidden != 0, now_ms.max(0) as u64))
}
