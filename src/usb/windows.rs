//! Match the drive to a disk, then walk its PnP parents to the actual USB hub port.
use super::Speed;
use std::{
    fs::File,
    mem::{offset_of, size_of, size_of_val},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*, Usb::*},
        System::{IO::DeviceIoControl, Ioctl::*},
    },
    core::GUID,
};

fn interfaces(class: &GUID, device: Option<&[u16]>) -> Option<Vec<Vec<u16>>> {
    let id = device.map_or(null(), |id| id.as_ptr());
    let mut count = 0;
    // SAFETY: id is null or a terminated device ID. The list length is in u16s.
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut count, class, id, 0) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0; count as usize];
        if CM_Get_Device_Interface_ListW(class, id, list.as_mut_ptr(), count, 0) != CR_SUCCESS {
            return None;
        }
        Some(
            list.split_inclusive(|c| *c == 0)
                .take_while(|p| p.len() > 1)
                .map(<[u16]>::to_vec)
                .collect(),
        )
    }
}

fn open(path: &[u16]) -> Option<File> {
    let name = std::ffi::OsString::from_wide(path.strip_suffix(&[0])?);
    // No read/write access to the disk is needed for these metadata requests.
    File::options().access_mode(0).open(name).ok()
}

fn query(file: &File, code: u32, buf: &mut [u8]) -> Option<usize> {
    let mut returned = 0;
    let len = buf.len() as u32;
    let ptr = buf.as_mut_ptr().cast();
    // SAFETY: these buffered control requests accept a single in/out buffer.
    // The file and mutable buffer are valid through the synchronous call.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            ptr,
            if code == IOCTL_STORAGE_GET_DEVICE_NUMBER {
                0
            } else {
                len
            },
            ptr,
            len,
            &mut returned,
            null_mut(),
        )
    };
    (ok != 0).then_some(returned as usize)
}

fn disk_number(file: &File) -> Option<u32> {
    let mut buf = [0; size_of::<STORAGE_DEVICE_NUMBER>()];
    if query(file, IOCTL_STORAGE_GET_DEVICE_NUMBER, &mut buf)? < buf.len() {
        return None;
    }
    let start = offset_of!(STORAGE_DEVICE_NUMBER, DeviceNumber);
    Some(u32::from_le_bytes(buf[start..start + 4].try_into().ok()?))
}

fn device_node(interface: &[u16]) -> Option<u32> {
    let mut id = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut len = size_of_val(&id) as u32;
    let mut kind = 0;
    let mut node = 0;
    // SAFETY: interface comes from the terminated device list. Property length
    // is specified in bytes, and the device ID is returned as a terminated string.
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            interface.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            id.as_mut_ptr().cast(),
            &mut len,
            0,
        ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
        {
            return None;
        }
        (CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) == CR_SUCCESS).then_some(node)
    }
}

fn hub_port(mut node: u32) -> Option<(File, u32)> {
    loop {
        let mut parent = 0;
        let mut id = [0; MAX_DEVICE_ID_LEN as usize];
        // SAFETY: the parent is returned by Configuration Manager, and the device
        // ID buffer length is specified in characters.
        unsafe {
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS
                || CM_Get_Device_IDW(parent, id.as_mut_ptr(), id.len() as u32, 0) != CR_SUCCESS
            {
                return None;
            }
        }
        if let Some(path) = interfaces(&GUID_DEVINTERFACE_USB_HUB, Some(&id))?.first() {
            let mut port = 0u32;
            let mut kind = 0;
            let mut len = size_of_val(&port) as u32;
            // SAFETY: the direct child's address is a 32-bit USB port number.
            let status = unsafe {
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_Address,
                    &mut kind,
                    (&raw mut port).cast(),
                    &mut len,
                    0,
                )
            };
            if status != CR_SUCCESS || kind != DEVPROP_TYPE_UINT32 || port == 0 {
                return None;
            }
            return Some((open(path)?, port));
        }
        node = parent;
    }
}

pub(super) fn detect(root: &Path) -> Option<Speed> {
    let drive = root.to_str()?.strip_suffix('\\')?;
    let volume: Vec<u16> = format!(r"\\.\{drive}").encode_utf16().chain([0]).collect();
    let disk = disk_number(&open(&volume)?)?;
    let path = interfaces(&GUID_DEVINTERFACE_DISK, None)?
        .into_iter()
        .find(|p| open(p).and_then(|file| disk_number(&file)) == Some(disk))?;
    let (hub, port) = hub_port(device_node(&path)?)?;

    // EX can report USB 2.0 even on a faster port. V2 exposes operating speed
    // separately from capability. Only use the operating bits (0 and 2).
    let mut v2 = [0u8; size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>()];
    let len = v2.len() as u32;
    v2[..4].copy_from_slice(&port.to_le_bytes());
    v2[4..8].copy_from_slice(&len.to_le_bytes());
    v2[8] = 4; // SupportedUsbProtocols.Usb300
    if query(
        &hub,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2,
        &mut v2,
    )? < v2.len()
    {
        return None;
    }
    let flags = v2[offset_of!(USB_NODE_CONNECTION_INFORMATION_EX_V2, Flags)];
    if let Some(speed) = super::operating_speed(flags) {
        return Some(speed);
    }
    // Leave room for the variable-length array of open endpoint descriptors.
    let mut ex =
        [0; size_of::<USB_NODE_CONNECTION_INFORMATION_EX>() + 30 * size_of::<USB_PIPE_INFO>()];
    ex[..4].copy_from_slice(&port.to_le_bytes());
    if query(&hub, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, &mut ex)?
        < offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, PipeList)
        || ex[offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, ConnectionStatus)]
            != DeviceConnected as u8
    {
        return None;
    }
    match ex[offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, Speed)] as i32 {
        speed if speed == UsbHighSpeed => Some(Speed::High),
        speed if speed == UsbFullSpeed => Some(Speed::Full),
        _ => None,
    }
}
