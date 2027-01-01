//! Inspect USB links without opening any videos or starting an import.
use camdump3000::{usb::link_speed, volumes::mounted};

fn main() -> anyhow::Result<()> {
    for volume in mounted()? {
        let label = link_speed(&volume.root).map_or("Speed unavailable", |s| s.label());
        println!("{} — {label}", volume.name);
    }
    Ok(())
}
