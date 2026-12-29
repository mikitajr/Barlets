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
    IAudioSessionNotification_Impl, IMMNotificationClient, IMMNotificationClient_Impl,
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
    pub(super) fn new(wake: Arc<dyn Fn(bool) + Send + Sync>) -> Self {
        Self {
            device: DeviceSink {
                wake: Arc::clone(&wake),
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
        _flow: EDataFlow,
        _role: ERole,
        _pwstrdefaultdeviceid: &windows_core::PCWSTR,
    ) -> windows_core::Result<()> {
        (self.wake)(true);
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
