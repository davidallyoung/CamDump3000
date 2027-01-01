//! Negotiated link speed for a specific mounted volume, independent of file throughput.
use std::path::Path;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Full,
    High,
    Super,
    SuperPlus,
    SuperPlusDual,
}

impl Speed {
    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "USB Full Speed · 12 Mbps",
            Self::High => "USB 2.0 · 480 Mbps",
            Self::Super => "USB 3.0 · 5 Gbps",
            Self::SuperPlus => "USB 3.x · 10 Gbps+",
            Self::SuperPlusDual => "USB 3.x · 20 Gbps",
        }
    }
}

pub fn link_speed(root: &Path) -> Option<Speed> {
    #[cfg(target_os = "macos")]
    {
        macos::detect(root)
    }
    #[cfg(windows)]
    {
        windows::detect(root)
    }
}

// Windows V2 also sets capability flags for a USB 3 device running at USB 2.
#[cfg(any(windows, test))]
fn operating_speed(flags: u8) -> Option<Speed> {
    if flags & 0b0100 != 0 {
        Some(Speed::SuperPlus)
    } else if flags & 0b0001 != 0 {
        Some(Speed::Super)
    } else {
        None
    }
}

#[test]
fn distinguish_usb_capability_from_negotiated_speed() {
    assert_eq!(operating_speed(0b1010), None);
    assert_eq!(operating_speed(0b1011), Some(Speed::Super));
    assert_eq!(operating_speed(0b1111), Some(Speed::SuperPlus));
    assert_eq!(Speed::High.label(), "USB 2.0 · 480 Mbps");
    assert_eq!(Speed::Super.label(), "USB 3.0 · 5 Gbps");
}
