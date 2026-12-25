//! Platform details: how many cores to use.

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

/// Memory of the machine and of this process, in bytes (0: unknown).
#[derive(Default, Clone, Copy, Debug)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    /// this process now (working set) and at most so far
    pub used_now: u64,
    pub used_peak: u64,
}

#[cfg(windows)]
pub fn memory() -> Memory {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut m = Memory::default();
    unsafe {
        let mut st: MEMORYSTATUSEX = std::mem::zeroed();
        st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut st) != 0 {
            m.total = st.ullTotalPhys;
            m.available = st.ullAvailPhys;
        }
        let mut pc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pc, pc.cb) != 0 {
            m.used_now = pc.WorkingSetSize as u64;
            m.used_peak = pc.PeakWorkingSetSize as u64;
        }
    }
    m
}

#[cfg(not(windows))]
pub fn memory() -> Memory {
    let kb = |text: &str, key: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let me = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    Memory {
        total: kb(&info, "MemTotal:"),
        available: kb(&info, "MemAvailable:"),
        used_now: kb(&me, "VmRSS:"),
        used_peak: kb(&me, "VmHWM:"),
    }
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
