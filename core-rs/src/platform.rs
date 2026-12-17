//! Platform details: where onnxruntime is, and how many cores to use.
use std::path::PathBuf;

/// onnxruntime next to this library (Windows: the folder of magi_core.dll, so
/// an older onnxruntime.dll in System32 is never picked up). ORT_DYLIB_PATH
/// overrides it.
pub fn onnxruntime_path() -> PathBuf {
    if let Ok(p) = std::env::var("ORT_DYLIB_PATH") {
        return PathBuf::from(p);
    }
    let name = if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    };
    match own_dir() {
        Some(d) => d.join(name),
        None => PathBuf::from(name),
    }
}

#[cfg(windows)]
fn own_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    unsafe {
        let mut h: HMODULE = std::ptr::null_mut();
        let addr = own_dir as *const u16;
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr,
            &mut h,
        ) == 0
        {
            return None;
        }
        let mut buf = vec![0u16; 32768];
        let n = GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let p = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
        p.parent().map(|d| d.to_path_buf())
    }
}

#[cfg(not(windows))]
fn own_dir() -> Option<PathBuf> {
    None
}

/// Physical performance cores, at most 8; 4 when unknown.
#[cfg(windows)]
pub fn physical_cores() -> usize {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    unsafe {
        let mut len: u32 = 0;
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len);
        if len == 0 {
            return 4;
        }
        // u64 elements: the records are read in place and need 8-byte alignment.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            &mut len,
        ) == 0
        {
            return 4;
        }
        // On hybrid CPUs (performance + efficiency cores) count only the
        // fastest class: llama.cpp and ONNX Runtime wait for their slowest
        // thread, so a thread on an efficiency core slows every step.
        let mut classes = Vec::new();
        let mut off = 0usize;
        while off < len as usize {
            let info = &*((buf.as_ptr() as *const u8).add(off)
                as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
            if info.Relationship == RelationProcessorCore {
                classes.push(info.Anonymous.Processor.EfficiencyClass);
            }
            if info.Size == 0 {
                break;
            }
            off += info.Size as usize;
        }
        let count = fastest_class_count(&classes);
        if count > 0 {
            count.min(8)
        } else {
            4
        }
    }
}

/// Cores in the highest efficiency class (all of them on non-hybrid CPUs),
/// but at least 4 when there are 4 cores: two performance cores alone
/// (e.g. 2P + 8E laptops) are slower than adding two efficiency cores.
pub fn fastest_class_count(classes: &[u8]) -> usize {
    let top = classes.iter().copied().max().unwrap_or(0);
    let fast = classes.iter().filter(|&&c| c == top).count();
    fast.max(classes.len().min(4))
}

#[cfg(not(windows))]
pub fn physical_cores() -> usize {
    4
}

#[cfg(test)]
mod tests {
    #[test]
    fn hybrid_counts_performance_cores() {
        assert_eq!(super::fastest_class_count(&[0, 0, 0, 0]), 4); // i3, no E-cores
        assert_eq!(super::fastest_class_count(&[1, 1, 0, 0, 0, 0, 0, 0]), 4); // 2P + 6E
        assert_eq!(
            super::fastest_class_count(&[1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            6
        ); // 6P + 8E
        assert_eq!(super::fastest_class_count(&[0, 0]), 2);
        assert_eq!(super::fastest_class_count(&[]), 0);
    }
}
