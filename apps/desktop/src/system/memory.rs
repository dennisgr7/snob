use std::time::Duration;

const GPU_LOG_ENV: &str = "SNOB_GPU_LOG";
const GPU_LOG_INTERVAL: Duration = Duration::from_secs(5);
const MIB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemory {
    pub dedicated: u64,
    pub shared: u64,
}

impl GpuMemory {
    pub fn saturating_add(self, other: Self) -> Self {
        Self {
            dedicated: self.dedicated.saturating_add(other.dedicated),
            shared: self.shared.saturating_add(other.shared),
        }
    }

    pub fn dedicated_mb(self) -> f64 {
        self.dedicated as f64 / MIB
    }

    pub fn shared_mb(self) -> f64 {
        self.shared as f64 / MIB
    }
}

impl std::ops::Add for GpuMemory {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        self.saturating_add(rhs)
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / MIB)
}

fn gpu_log_enabled() -> bool {
    std::env::var_os(GPU_LOG_ENV).is_some()
}

#[cfg(windows)]
pub fn gpu_memory() -> Option<GpuMemory> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1,
    };
    use windows::core::Interface;

    // SAFETY: `CreateDXGIFactory1` creates a new DXGI factory COM object with no preconditions.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut total = GpuMemory::default();
    let mut queried = false;
    let mut index = 0u32;
    loop {
        // SAFETY: `factory` is a valid `IDXGIFactory1` and `index` enumerates adapters until `DXGI_ERROR_NOT_FOUND`.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        index = index.saturating_add(1);
        let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() else {
            continue;
        };
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: `adapter3` is a valid `IDXGIAdapter3` and `local` is a valid writable output struct.
        let local_ok = unsafe {
            adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut local)
        }
        .is_ok();
        // SAFETY: `adapter3` is a valid `IDXGIAdapter3` and `non_local` is a valid writable output struct.
        let non_local_ok = unsafe {
            adapter3.QueryVideoMemoryInfo(
                0,
                DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
                &raw mut non_local,
            )
        }
        .is_ok();
        if local_ok || non_local_ok {
            queried = true;
            total = total
                + GpuMemory {
                    dedicated: if local_ok { local.CurrentUsage } else { 0 },
                    shared: if non_local_ok {
                        non_local.CurrentUsage
                    } else {
                        0
                    },
                };
        }
    }
    queried.then_some(total)
}

#[cfg(not(windows))]
pub fn gpu_memory() -> Option<GpuMemory> {
    None
}

#[cfg(windows)]
pub fn trim_working_set() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

    // SAFETY: `GetCurrentProcess` returns the current process pseudo-handle, and passing
    // `usize::MAX` for both limits asks Windows to empty the process working set.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

#[cfg(not(windows))]
pub fn trim_working_set() {}

pub fn log_gpu(when: &'static str) {
    if !gpu_log_enabled() {
        return;
    }
    if let Some(mem) = gpu_memory() {
        tracing::info!(
            when,
            dedicated_mb = %format_mb(mem.dedicated),
            shared_mb = %format_mb(mem.shared),
            "gpu memory"
        );
    }
}

pub fn start_gpu_log() {
    if !gpu_log_enabled() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("gpu-log".into())
        .spawn(|| {
            loop {
                if let Some(mem) = gpu_memory() {
                    tracing::info!(
                        dedicated_mb = %format_mb(mem.dedicated),
                        shared_mb = %format_mb(mem.shared),
                        "gpu memory"
                    );
                }
                std::thread::sleep(GPU_LOG_INTERVAL);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_memory_adds_and_formats_in_megabytes() {
        let a = GpuMemory {
            dedicated: 10 * 1024 * 1024,
            shared: 2 * 1024 * 1024 + 512 * 1024,
        };
        let b = GpuMemory {
            dedicated: 5 * 1024 * 1024,
            shared: 512 * 1024,
        };
        let total = a + b;
        assert_eq!(
            total,
            GpuMemory {
                dedicated: 15 * 1024 * 1024,
                shared: 3 * 1024 * 1024,
            }
        );
        assert_eq!(format_mb(total.dedicated), "15.0");
        assert_eq!(format_mb(total.shared), "3.0");
        assert!((total.dedicated_mb() - 15.0).abs() < 1e-6);
        assert!((total.shared_mb() - 3.0).abs() < 1e-6);

        let saturated = GpuMemory {
            dedicated: u64::MAX,
            shared: u64::MAX,
        } + GpuMemory {
            dedicated: 1,
            shared: 1,
        };
        assert_eq!(saturated.dedicated, u64::MAX);
        assert_eq!(saturated.shared, u64::MAX);
    }

    #[test]
    fn gpu_memory_smoke_test() {
        let reading = gpu_memory();
        #[cfg(windows)]
        assert!(reading.is_some());
        #[cfg(not(windows))]
        assert!(reading.is_none());
    }
}
