//! VST3 controller metadata and finite parameter conversion sharing the authoritative UI registry.

#![expect(
    unsafe_code,
    reason = "implements controller COM methods and bounded UTF-16 host string access"
)]

#[cfg(feature = "editor")]
use std::ffi::CStr;
use std::ffi::c_char;
use std::sync::Arc;

use vst3::ComRef;
use vst3::Steinberg::Vst::{
    IComponentHandler, IEditControllerTrait, ParamID, ParamValue, ParameterInfo, ParameterInfo_::ParameterFlags_,
    String128, TChar,
};
use vst3::Steinberg::{IBStream, IPlugView, kInternalError, kInvalidArgument, kResultFalse, kResultOk, tresult};

use super::component::Component;
use super::state;
use super::text::write_utf16;
use crate::description::PluginDescription;
use crate::runtime::contain_panic;

#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;

impl<P: PluginDescription> IEditControllerTrait for Component<P> {
    unsafe fn setComponentState(&self, stream: *mut IBStream) -> tresult {
        contain_panic(kInternalError, || {
            // SAFETY: the host supplies a stream live throughout this non-audio callback, or null.
            if unsafe { state::restore(stream, self) }.is_ok() {
                self.latency_notifications.publish();
                kResultOk
            } else {
                kResultFalse
            }
        })
    }

    unsafe fn setState(&self, _stream: *mut IBStream) -> tresult {
        // Component state is authoritative. No separate controller-only state is required.
        kResultOk
    }

    unsafe fn getState(&self, _stream: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> i32 {
        i32::try_from(P::SCHEMA.parameters.len()).unwrap_or_default()
    }

    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        let Some(spec) = u32::try_from(index).ok().and_then(|id| P::SCHEMA.parameter(id)) else {
            return kInvalidArgument;
        };
        if info.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides a writable ParameterInfo.
        let info = unsafe { &mut *info };
        info.id = spec.id;
        write_utf16(spec.title, &mut info.title);
        write_utf16(spec.title, &mut info.shortTitle);
        write_utf16(spec.units, &mut info.units);
        info.stepCount = spec.step_count().cast_signed();
        info.defaultNormalizedValue = spec.default_normalized;
        info.unitId = 0;
        info.flags = ParameterFlags_::kNoFlags;
        for (applies, flag) in [
            (spec.automatable, ParameterFlags_::kCanAutomate),
            (!spec.choices().is_empty(), ParameterFlags_::kIsList),
            (spec.id == P::BYPASS_PARAMETER, ParameterFlags_::kIsBypass),
        ] {
            if applies {
                info.flags |= flag;
            }
        }
        kResultOk
    }

    unsafe fn getParamStringByValue(&self, id: ParamID, value: ParamValue, string: *mut String128) -> tresult {
        let Some(spec) = P::SCHEMA
            .parameter(id)
            .filter(|_| value.is_finite() && !string.is_null())
        else {
            return kInvalidArgument;
        };
        // SAFETY: the host provides one writable fixed UTF-16 String128.
        write_utf16(&spec.format(value), unsafe { &mut *string });
        kResultOk
    }

    unsafe fn getParamValueByString(&self, id: ParamID, string: *mut TChar, value: *mut ParamValue) -> tresult {
        let Some(spec) = P::SCHEMA
            .parameter(id)
            .filter(|_| !string.is_null() && !value.is_null())
        else {
            return kInvalidArgument;
        };
        let mut units = Vec::new();
        for index in 0..128 {
            // SAFETY: the host provides terminated UTF-16 text. Reads stop at its first NUL.
            let unit = unsafe { string.add(index).read() };
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        let Ok(text) = String::from_utf16(&units) else {
            return kResultFalse;
        };
        let Some(normalized) = spec.parse(&text) else {
            return kResultFalse;
        };
        // SAFETY: the host provides one writable normalized value slot.
        unsafe { value.write(normalized) };
        kResultOk
    }

    unsafe fn normalizedParamToPlain(&self, id: ParamID, value: ParamValue) -> ParamValue {
        P::SCHEMA
            .parameter(id)
            .filter(|_| value.is_finite())
            .map_or(0.0, |spec| spec.normalized_to_plain(value))
    }

    unsafe fn plainParamToNormalized(&self, id: ParamID, value: ParamValue) -> ParamValue {
        P::SCHEMA
            .parameter(id)
            .filter(|_| value.is_finite())
            .map_or(0.0, |spec| spec.plain_to_normalized(value))
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        self.parameters.get(id).unwrap_or_default()
    }

    unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
        if self.parameters.set(id, value) {
            self.latency_notifications.publish();
            kResultOk
        } else {
            kInvalidArgument
        }
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        // SAFETY: the host supplies a live handler or null. The retained COM reference owns its lifetime.
        let handler = unsafe { ComRef::from_raw(handler) }.map(|handler| Arc::new(handler.to_com_ptr()));
        // Dropping the old handler after unlocking permits its release callback to reenter this controller.
        let old = std::mem::replace(
            &mut *self.handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            handler,
        );
        drop(old);
        // SAFETY: the SDK annotates setComponentHandler as UI-thread. Reference-count callbacks have returned,
        // and notification delivery snapshots whichever handler is current after any reentrant replacement.
        unsafe { self.latency_notifications.enter_interface_thread() };
        kResultOk
    }

    unsafe fn createView(&self, name: *const c_char) -> *mut IPlugView {
        #[cfg(feature = "editor")]
        {
            // SAFETY: a non-null view name is a terminated host string valid throughout this call.
            if !name.is_null() && unsafe { CStr::from_ptr(name) } == c"editor" {
                // SAFETY: the SDK annotates createView as UI-thread.
                unsafe { self.latency_notifications.enter_interface_thread() };
                return super::view::PlugView::<P>::create(
                    Arc::clone(&self.parameters),
                    Arc::clone(&self.shared),
                    Arc::clone(&self.handler),
                    Arc::clone(&self.latency_notifications),
                    Arc::clone(&self.geometry),
                );
            }
        }
        let _ = name;
        std::ptr::null_mut()
    }
}
