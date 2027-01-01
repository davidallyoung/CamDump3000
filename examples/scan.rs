//! Read-only camera discovery. No destination is opened.
use camdump3000::{
    library::day,
    scan,
    volumes::{mounted, volume_id},
};
use std::collections::BTreeMap;
fn main() -> anyhow::Result<()> {
    for camera in mounted()? {
        let files = scan(&camera.root)?;
        let mut days = BTreeMap::new();
        for file in &files {
            anyhow::ensure!(volume_id(file)? == camera.id, "Unexpected nested mount");
            *days.entry(day(file)?).or_insert(0) += 1;
        }
        println!("{} — {} MP4 files", camera.name, files.len());
        for (date, count) in days {
            println!("  {date}  {count}")
        }
    }
    Ok(())
}
