//! Plain values across the boundary to JavaScript.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNull, NSNumber, NSString};

use crate::document::ScriptValue;

/// `None` for anything but a string, number, boolean or null.
pub(super) fn from_object(object: &AnyObject) -> Option<ScriptValue> {
    if let Some(text) = object.downcast_ref::<NSString>() {
        return Some(ScriptValue::Text(text.to_string()));
    }

    if let Some(number) = object.downcast_ref::<NSNumber>() {
        // WebKit hands over a JavaScript boolean as CFBoolean, which compares equal to 1 and 0
        // but is an object of its own class.
        let boolean = NSNumber::new_bool(true);

        return Some(if number.class() == boolean.class() {
            ScriptValue::Bool(number.as_bool())
        } else {
            ScriptValue::Number(number.as_f64())
        });
    }

    object.downcast_ref::<NSNull>().map(|_| ScriptValue::Null)
}

pub(super) fn from_message(body: &AnyObject) -> Option<Vec<ScriptValue>> {
    let array = body.downcast_ref::<NSArray>()?;

    array.iter().map(|item| from_object(&item)).collect()
}

fn to_object(value: &ScriptValue) -> Retained<AnyObject> {
    match value {
        ScriptValue::Null => NSNull::null().into(),
        ScriptValue::Bool(value) => NSNumber::new_bool(*value).into(),
        ScriptValue::Number(value) => NSNumber::new_f64(*value).into(),
        ScriptValue::Text(value) => NSString::from_str(value).into(),
    }
}

pub(super) fn arguments(
    arguments: &[(&str, ScriptValue)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let names: Vec<_> = arguments
        .iter()
        .map(|(name, _)| NSString::from_str(name))
        .collect();
    let names: Vec<_> = names.iter().map(|name| &**name).collect();
    let values: Vec<_> = arguments
        .iter()
        .map(|(_, value)| to_object(value))
        .collect();

    NSDictionary::from_retained_objects(&names, &values)
}

/// Whether `object` answers `selector`, for the few calls newer systems may drop.
pub(super) fn responds(object: &AnyObject, selector: objc2::runtime::Sel) -> bool {
    // SAFETY: every object WebKit and AppKit hand out inherits `respondsToSelector:`.
    unsafe { msg_send![object, respondsToSelector: selector] }
}
