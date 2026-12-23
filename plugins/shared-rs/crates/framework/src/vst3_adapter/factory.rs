//! VST3 factory that offers the one component of a plugin.

#![expect(unsafe_code, reason = "implements the host-facing VST3 factory ABI")]

use std::ffi::c_void;
use std::marker::PhantomData;

use vst3::Steinberg::{
    FIDString, FUnknown, IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo,
    PClassInfo2, PFactoryInfo, TUID, kInvalidArgument, kResultFalse, kResultOk, tresult,
};
use vst3::{Class, ComPtr, ComWrapper, uid};

use super::component::Component;
use super::text::write_ascii;
use crate::description::PluginDescription;

/// Constructs one class exposing both processor and controller interfaces.
pub struct Factory<P>(PhantomData<P>);

impl<P: PluginDescription> Factory<P> {
    /// Class id of the plugin's component.
    const COMPONENT_ID: TUID = {
        let [first, second, third, fourth] = P::IDENTITY.component_id;
        uid(first, second, third, fourth)
    };

    /// Creates the factory without loading a native module.
    ///
    /// # Panics
    ///
    /// Never panics, because the factory declares its interface statically.
    #[must_use]
    pub fn create() -> ComPtr<IPluginFactory> {
        ComWrapper::new(Self(PhantomData))
            .to_com_ptr::<IPluginFactory>()
            .expect("the factory declares its interface")
    }
}

impl<P: PluginDescription> Class for Factory<P> {
    type Interfaces = (IPluginFactory, IPluginFactory2);
}

impl<P: PluginDescription> IPluginFactoryTrait for Factory<P> {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        if info.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides one writable factory description.
        let info = unsafe { &mut *info };
        write_ascii(P::IDENTITY.vendor, &mut info.vendor);
        write_ascii(P::IDENTITY.url, &mut info.url);
        write_ascii(P::IDENTITY.email, &mut info.email);
        info.flags = 0;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        1
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        if index != 0 || info.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides one writable class description.
        let info = unsafe { &mut *info };
        info.cid = Self::COMPONENT_ID;
        info.cardinality = i32::MAX;
        write_ascii("Audio Module Class", &mut info.category);
        write_ascii(P::IDENTITY.name, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, object: *mut *mut c_void) -> tresult {
        if object.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides one writable pointer slot.
        unsafe { object.write(std::ptr::null_mut()) };
        if cid.is_null() || iid.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: class identifiers contain 16 readable bytes, without an alignment requirement.
        if unsafe { cid.cast::<TUID>().read_unaligned() } != Self::COMPONENT_ID {
            return kResultFalse;
        }
        let Some(unknown) = ComWrapper::new(Component::<P>::new()).to_com_ptr::<FUnknown>() else {
            return kResultFalse;
        };
        let pointer = unknown.as_ptr();
        // SAFETY: the object is live, iid contains 16 bytes, and queryInterface transfers an owned reference.
        unsafe { ((*(*pointer).vtbl).queryInterface)(pointer, iid.cast(), object) }
    }
}

impl<P: PluginDescription> IPluginFactory2Trait for Factory<P> {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        if index != 0 || info.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides one writable extended class description.
        let info = unsafe { &mut *info };
        info.cid = Self::COMPONENT_ID;
        info.cardinality = i32::MAX;
        write_ascii("Audio Module Class", &mut info.category);
        write_ascii(P::IDENTITY.name, &mut info.name);
        info.classFlags = 0;
        write_ascii(P::IDENTITY.vst3_categories, &mut info.subCategories);
        write_ascii(P::IDENTITY.vendor, &mut info.vendor);
        write_ascii(P::IDENTITY.version, &mut info.version);
        write_ascii("VST 3.8.0", &mut info.sdkVersion);
        kResultOk
    }
}
