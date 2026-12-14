// wstrace - JSON Export Writer

use std::fs::File;
use std::io::Result;
use std::path::Path;

use crate::event::TraceEvent;

pub fn export_json<P: AsRef<Path>>(path: P, events: &[TraceEvent]) -> Result<()> {
    let file = File::create(path.as_ref())?;
    serde_json::to_writer_pretty(file, events).map_err(std::io::Error::other)?;
    println!(
        "[OK] JSON trace report exported: {}",
        path.as_ref().display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventCategory;

    #[test]
    fn test_export_json_roundtrip_and_empty_slice() {
        let tmp =
            std::env::temp_dir().join(format!("wstrace_json_test_{}.json", std::process::id()));
        let events = vec![TraceEvent::new(
            1,
            100,
            200,
            EventCategory::FileSystem,
            "CreateFileW",
            "C:\\Windows\\win.ini",
            "STATUS_SUCCESS",
            false,
        )];
        export_json(&tmp, &events).expect("export_json should succeed");
        let raw = std::fs::read_to_string(&tmp).expect("read exported json");
        let parsed: Vec<TraceEvent> = serde_json::from_str(&raw).expect("valid json array");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].target, "C:\\Windows\\win.ini");

        export_json(&tmp, &[]).expect("empty export_json should succeed");
        let empty_raw = std::fs::read_to_string(&tmp).expect("read empty json");
        let empty_parsed: Vec<TraceEvent> = serde_json::from_str(&empty_raw).expect("valid empty");
        assert!(empty_parsed.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_json_invalid_directory_returns_error() {
        let bad_path = std::env::temp_dir()
            .join("wstrace_nonexistent_dir_xyz_999")
            .join("out.json");
        let res = export_json(&bad_path, &[]);
        assert!(res.is_err());
    }
}
