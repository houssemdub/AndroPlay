//! Host doctor orchestration.

use androplay_platform::{probe_host_hardware, HostHardwareInfo};
use androplay_vmm::{discover_runtimes, run_doctor, DoctorReport, RuntimeDiscovery};

/// Probes hardware, discovers runtimes, and runs the doctor checks.
pub fn run_host_doctor() -> (HostHardwareInfo, RuntimeDiscovery, DoctorReport) {
    let host = probe_host_hardware();
    let runtimes = discover_runtimes();
    let report = run_doctor(&host, &runtimes);
    (host, runtimes, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_counts_match_checks() {
        let (_, _, report) = run_host_doctor();
        assert_eq!(
            report.checks.len(),
            report.passed + report.warned + report.failed
        );
    }
}
