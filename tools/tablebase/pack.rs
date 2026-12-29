//! Write and read back the compressed table for either rule set.
use super::Result;
use palace::observation_open::packed::{pack, Codec, Mode, PackedTable};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub(super) fn pack_verified(raw: &Path, path: &Path) -> Result<()> {
    if !cfg!(feature = "observer-zstd") {
        return Err("compile with --features observer-zstd to write Zstd output".into());
    }
    if raw == path {
        return Err("RAW and PACKED paths must differ".into());
    }
    let source = fs::read(raw)?;
    if path.exists() {
        let bytes = fs::read(path)?;
        let table = PackedTable::open(&bytes)?;
        if table.mode() != Mode::Recommend || table.codec() != Codec::Zstd {
            return Err("existing packed output has different settings; choose another path".into());
        }
        table.verify(&source, false)?;
        println!("Verified existing packed table: {} rows, {} bytes ({})", table.rows(), bytes.len(), path.display());
        return Ok(());
    }
    let (bytes, stats) = pack(&source, Mode::Recommend, Codec::Zstd, 1024)?;
    PackedTable::open(&bytes)?.verify(&source, false)?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or("missing output filename")?;
    let mut temp_name = OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = parent.join(temp_name);
    let mut file = OpenOptions::new().create_new(true).write(true).open(&temp)?;
    let result = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        // Link is atomic and refuses to replace an unexpected existing file.
        fs::hard_link(&temp, path)?;
        Ok(())
    })();
    let _ = fs::remove_file(&temp);
    result?;
    println!(
        "Verified {} rows; packed {} → {} bytes in {} blocks ({})",
        stats.rows,
        source.len(),
        bytes.len(),
        stats.blocks,
        path.display()
    );
    Ok(())
}
