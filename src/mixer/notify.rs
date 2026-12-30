//! Windows may invoke these on arbitrary MTA threads. Only signal the owner.
//! Unregistration and releasing interfaces always happen outside a callback.
use std::sync::Arc;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionDisconnectReason, AudioSessionState,
    AudioSessionStateExpired, DEVICE_STATE, EDataFlow, ERole, IAudioSessionControl,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMNotificationClient, IMMNotificationClient_Impl, eMultimedia,
    eRender,
};

type Wake = Arc<dyn Fn(bool) + Send + Sync>;

pub(super) const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows_core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

pub(super) struct Sinks {
    pub(super) device: IMMNotificationClient,
    pub(super) volume: IAudioEndpointVolumeCallback,
    pub(super) session: IAudioSessionEvents,
    pub(super) created: IAudioSessionNotification,
}

impl Sinks {
    pub(super) fn new(capture_only: bool, wake: Wake) -> Self {
        Self {
            device: DeviceSink {
                wake: Arc::clone(&wake),
                capture_only,
            }
            .into(),
            volume: VolumeSink {
                wake: Arc::clone(&wake),
            }
            .into(),
            session: SessionSink {
                wake: Arc::clone(&wake),
            }
            .into(),
            created: CreatedSink { wake }.into(),
        }
    }
}

#[windows::core::implement(IMMNotificationClient)]
struct DeviceSink {
    wake: Wake,
    capture_only: bool,
}

impl IMMNotificationClient_Impl for DeviceSink_Impl {
    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &windows_core::PCWSTR,
        _dwnewstate: DEVICE_STATE,
    ) -> windows_core::Result<()> {
        (self.wake)(true);
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &windows_core::PCWSTR) -> windows_core::Result<()> {
        (self.wake)(true);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &windows_core::PCWSTR) -> windows_core::Result<()> {
        (self.wake)(true);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &windows_core::PCWSTR,
    ) -> windows_core::Result<()> {
        // Audio::default_device binds only the multimedia role. A pinned
        // mic has no render binding until the full mixer is opened.
        if role == eMultimedia && !(self.capture_only && flow == eRender) {
            (self.wake)(true);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &windows_core::PCWSTR,
        key: &PROPERTYKEY,
    ) -> windows_core::Result<()> {
        if key.fmtid == PKEY_DEVICE_FRIENDLY_NAME.fmtid && key.pid == PKEY_DEVICE_FRIENDLY_NAME.pid
        {
            (self.wake)(true);
        }
        Ok(())
    }
}

#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct VolumeSink {
    wake: Wake,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeSink_Impl {
    fn OnNotify(&self, _pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
        (self.wake)(false);
        Ok(())
    }
}

#[windows::core::implement(IAudioSessionEvents)]
struct SessionSink {
    wake: Wake,
}

impl IAudioSessionEvents_Impl for SessionSink_Impl {
    fn OnDisplayNameChanged(
        &self,
        _newdisplayname: &windows_core::PCWSTR,
        _eventcontext: *const windows_core::GUID,
    ) -> windows_core::Result<()> {
        (self.wake)(false);
        Ok(())
    }

    fn OnIconPathChanged(
        &self,
        _newiconpath: &windows_core::PCWSTR,
        _eventcontext: *const windows_core::GUID,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(
        &self,
        _newvolume: f32,
        _newmute: windows_core::BOOL,
        _eventcontext: *const windows_core::GUID,
    ) -> windows_core::Result<()> {
        (self.wake)(false);
        Ok(())
    }

    fn OnChannelVolumeChanged(
        &self,
        _channelcount: u32,
        _newchannelvolumearray: *const f32,
        _changedchannel: u32,
        _eventcontext: *const windows_core::GUID,
    ) -> windows_core::Result<()> {
        (self.wake)(false);
        Ok(())
    }

    fn OnGroupingParamChanged(
        &self,
        _newgroupingparam: *const windows_core::GUID,
        _eventcontext: *const windows_core::GUID,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, newstate: AudioSessionState) -> windows_core::Result<()> {
        (self.wake)(newstate == AudioSessionStateExpired);
        Ok(())
    }

    fn OnSessionDisconnected(
        &self,
        _disconnectreason: AudioSessionDisconnectReason,
    ) -> windows_core::Result<()> {
        (self.wake)(true);
        Ok(())
    }
}

#[windows::core::implement(IAudioSessionNotification)]
struct CreatedSink {
    wake: Wake,
}

impl IAudioSessionNotification_Impl for CreatedSink_Impl {
    fn OnSessionCreated(
        &self,
        _newsession: windows_core::Ref<'_, IAudioSessionControl>,
    ) -> windows_core::Result<()> {
        (self.wake)(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, eMultimedia, eRender};
    use windows_core::PCWSTR;

    fn default_change(capture_only: bool, flow: EDataFlow, role: ERole) -> Option<bool> {
        let (tx, rx) = mpsc::channel();
        let sinks = Sinks::new(capture_only, Arc::new(move |b| tx.send(b).unwrap()));
        // Local callback implementation, never registered with an audio device.
        // A null ID represents removal of the last endpoint for this role.
        unsafe {
            sinks
                .device
                .OnDefaultDeviceChanged(flow, role, PCWSTR::null())
                .unwrap();
        }
        rx.try_recv().ok()
    }

    #[test]
    fn only_observed_default_roles_invalidate_bindings() {
        assert_eq!(default_change(false, eCapture, eConsole), None);
        assert_eq!(default_change(false, eRender, eCommunications), None);
        assert_eq!(default_change(false, eRender, eMultimedia), Some(true));
        assert_eq!(default_change(false, eCapture, eMultimedia), Some(true));
    }

    #[test]
    fn pinned_mic_ignores_playback_default_but_observes_capture_removal() {
        assert_eq!(default_change(true, eRender, eMultimedia), None);
        assert_eq!(default_change(true, eCapture, eMultimedia), Some(true));
    }
}
