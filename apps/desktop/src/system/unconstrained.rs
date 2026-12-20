use std::ffi::c_void;

use objc2::runtime::{AnyClass, Imp, Sel};
use objc2::{ffi, sel};

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

extern "C-unwind" fn as_asked(_: *mut c_void, _: Sel, frame: Rect, _: *mut c_void) -> Rect {
    frame
}

pub fn any_size() {
    let Some(class) = AnyClass::get(c"GPUIWindow") else {
        tracing::warn!("no GPUIWindow class: test windows stay held to the screen");
        return;
    };
    // SAFETY: the function has the selector's signature, `-(NSRect)
    // constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen`, which
    // the types string says; it is added to GPUI's subclass alone, which
    // does not define it, so NSWindow's is overridden for GPUI's windows.
    let added = unsafe {
        let imp: Imp = std::mem::transmute::<
            extern "C-unwind" fn(*mut c_void, Sel, Rect, *mut c_void) -> Rect,
            Imp,
        >(as_asked);
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(constrainFrameRect:toScreen:),
            imp,
            c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}@".as_ptr(),
        )
    };
    if !added.as_bool() {
        tracing::warn!(
            "GPUIWindow already constrains its frame: test windows stay held to the screen"
        );
    }
}
