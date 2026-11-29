//! Known security advisories against Java runtime builds.
//!
//! A runtime is affected when its probed version falls in an affected range of
//! an advisory, its architecture is one the advisory names, and this machine's
//! processor has every feature the flaw needs. All three are checked, so a
//! fixed build, an unaffected release line, an ARM runtime, or an x86-64
//! processor without the feature is never reported.
//!
//! The comparison is on the OpenJDK version every vendor reports in
//! `java.version`. A distribution that backports a fix without raising that
//! version still reads as affected, and the vendor is shown beside the warning
//! so the user can tell.
//!
//! [`KNOWN_ADVISORIES`] is data: a new advisory is a new entry, not new code.

use std::collections::BTreeSet;
use std::fmt;

use crate::adoptium::AdoptiumArchitecture;
use crate::version::JavaVersion;

/// One release line an advisory affects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffectedRelease {
    pub major: u32,
    /// The first affected build of the line.
    pub first_affected: JavaVersion,
    /// The first fixed build, or `None` when the line gets no fix.
    pub fixed_in: Option<JavaVersion>,
}

impl AffectedRelease {
    /// Every build of a line that gets no fix.
    const fn unfixed(major: u32) -> Self {
        Self {
            major,
            first_affected: JavaVersion::major_floor(major),
            fixed_in: None,
        }
    }

    /// Builds from the first of the line up to, not including, `fixed_in`.
    const fn fixed(major: u32, fixed_in: JavaVersion) -> Self {
        Self {
            major,
            first_affected: JavaVersion::major_floor(major),
            fixed_in: Some(fixed_in),
        }
    }

    /// Whether `version` is one of the affected builds. The vendor build
    /// number is ignored: a fix is identified by its version alone.
    fn contains(&self, version: JavaVersion) -> bool {
        let version = version.with_build(0);
        version.major == self.major
            && version >= self.first_affected
            && self.fixed_in.is_none_or(|fixed| version < fixed)
    }
}

/// A published flaw in Java runtime builds.
#[derive(Debug, PartialEq, Eq)]
pub struct RuntimeAdvisory {
    /// The advisory identifier, such as a CVE id.
    pub id: &'static str,
    /// The name the flaw is known by, when it has one.
    pub name: Option<&'static str>,
    pub affected: &'static [AffectedRelease],
    /// The architecture the flaw exists on.
    pub architecture: AdoptiumArchitecture,
    /// Processor features, in `/proc/cpuinfo` spelling, that must all be
    /// present for the flaw to be reachable.
    pub cpu_features: &'static [&'static str],
    /// JVM arguments that turn the flaw off on an affected build.
    pub mitigation: &'static [&'static str],
}

impl RuntimeAdvisory {
    /// The identifier, with the name in parentheses when there is one.
    #[must_use]
    pub fn title(&self) -> String {
        match self.name {
            Some(name) => format!("{} ({name})", self.id),
            None => self.id.to_owned(),
        }
    }
}

/// Every advisory a runtime is checked against.
pub const KNOWN_ADVISORIES: &[RuntimeAdvisory] = &[JAVA4SHELL];

/// CVE-2026-114938: an out-of-bounds write in the AVX-512 intrinsic behind
/// `java.util.Base64` decoding.
///
/// Affected from 17.0.6 on the 17 line and from the first build of every later
/// line. Lines 18 to 20, 22 to 24 and 26 get no fix. See
/// <https://calif.io/java4shell> and
/// <https://openjdk.org/groups/vulnerability/advisories/2026-11-17>.
const JAVA4SHELL: RuntimeAdvisory = RuntimeAdvisory {
    id: "CVE-2026-114938",
    name: Some("Java4Shell"),
    affected: &[
        AffectedRelease {
            major: 17,
            first_affected: JavaVersion::new(17, 0, 6),
            fixed_in: Some(patched(17, 21, 1)),
        },
        AffectedRelease::unfixed(18),
        AffectedRelease::unfixed(19),
        AffectedRelease::unfixed(20),
        AffectedRelease::fixed(21, patched(21, 13, 1)),
        AffectedRelease::unfixed(22),
        AffectedRelease::unfixed(23),
        AffectedRelease::unfixed(24),
        AffectedRelease::fixed(25, patched(25, 5, 1)),
        AffectedRelease::unfixed(26),
        AffectedRelease::fixed(27, patched(27, 1, 1)),
    ],
    architecture: AdoptiumArchitecture::X64,
    cpu_features: &["avx512f", "avx512bw", "avx512vbmi", "bmi2"],
    mitigation: &["-XX:-UseBASE64Intrinsics"],
};

/// `major.0.update.patch`, the form an emergency fix is released under.
const fn patched(major: u32, update: u32, patch: u32) -> JavaVersion {
    JavaVersion {
        major,
        minor: 0,
        update,
        patch,
        build: 0,
    }
}

/// An advisory that affects one runtime on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdvisoryMatch {
    pub advisory: &'static RuntimeAdvisory,
    /// The first fixed build of the runtime's line, or `None` when the line
    /// gets no fix and only another major or the mitigation helps.
    pub fixed_in: Option<JavaVersion>,
}

impl fmt::Display for AdvisoryMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.advisory.title())?;
        match self.fixed_in {
            Some(fixed) => write!(f, ", fixed in {fixed}"),
            None => f.write_str(", no fixed build of this release"),
        }
    }
}

/// The processor a runtime would run on, as far as advisories care.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCpu {
    architecture: Option<AdoptiumArchitecture>,
    features: BTreeSet<String>,
}

impl HostCpu {
    /// The processor this process runs on.
    #[must_use]
    pub fn current() -> Self {
        Self {
            architecture: AdoptiumArchitecture::current(),
            features: current_features(),
        }
    }

    /// A processor of this architecture, in any of the JVM, Rust or Adoptium
    /// spellings, with these features in `/proc/cpuinfo` spelling.
    #[must_use]
    pub fn new<'a>(architecture: &str, features: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            architecture: AdoptiumArchitecture::from_java_arch(architecture),
            features: features.into_iter().map(str::to_owned).collect(),
        }
    }

    fn has_all(&self, features: &[&str]) -> bool {
        features
            .iter()
            .all(|feature| self.features.contains(*feature))
    }
}

/// The features of [`KNOWN_ADVISORIES`] this processor has.
#[cfg(target_arch = "x86_64")]
fn current_features() -> BTreeSet<String> {
    let detected = [
        ("avx512f", std::arch::is_x86_feature_detected!("avx512f")),
        ("avx512bw", std::arch::is_x86_feature_detected!("avx512bw")),
        (
            "avx512vbmi",
            std::arch::is_x86_feature_detected!("avx512vbmi"),
        ),
        ("bmi2", std::arch::is_x86_feature_detected!("bmi2")),
    ];
    detected
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[cfg(not(target_arch = "x86_64"))]
fn current_features() -> BTreeSet<String> {
    BTreeSet::new()
}

/// The advisories that affect a runtime of `version` built for
/// `runtime_arch` (its `os.arch`) when it runs on `cpu`.
#[must_use]
pub fn advisories_affecting(
    version: JavaVersion,
    runtime_arch: &str,
    cpu: &HostCpu,
) -> Vec<AdvisoryMatch> {
    let runtime_arch = AdoptiumArchitecture::from_java_arch(runtime_arch);
    KNOWN_ADVISORIES
        .iter()
        .filter(|advisory| {
            runtime_arch == Some(advisory.architecture)
                && cpu.architecture == Some(advisory.architecture)
                && cpu.has_all(advisory.cpu_features)
        })
        .filter_map(|advisory| {
            advisory
                .affected
                .iter()
                .find(|release| release.contains(version))
                .map(|release| AdvisoryMatch {
                    advisory,
                    fixed_in: release.fixed_in,
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const VBMI: [&str; 4] = ["avx512f", "avx512bw", "avx512vbmi", "bmi2"];

    fn affected(version: &str, arch: &str, cpu: &HostCpu) -> Vec<AdvisoryMatch> {
        advisories_affecting(JavaVersion::parse(version).expect(version), arch, cpu)
    }

    #[test]
    fn affected_builds_report_the_advisory_and_the_fixed_build() {
        let cpu = HostCpu::new("x86_64", VBMI);
        for (version, fixed) in [
            ("17.0.6", Some("17.0.21.1")),
            ("17.0.21+9", Some("17.0.21.1")),
            ("17.0.19+10-1-24.04.2-Ubuntu", Some("17.0.21.1")),
            ("21", Some("21.0.13.1")),
            ("21.0.13+11", Some("21.0.13.1")),
            ("25.0.5", Some("25.0.5.1")),
            ("27.0.1", Some("27.0.1.1")),
            ("26.0.2", None),
            ("18.0.2.1", None),
        ] {
            let found = affected(version, "amd64", &cpu);
            assert_eq!(found.len(), 1, "{version}");
            assert_eq!(found[0].advisory.id, "CVE-2026-114938", "{version}");
            assert_eq!(
                found[0].fixed_in.map(|fixed| fixed.to_string()),
                fixed.map(str::to_owned),
                "{version}"
            );
        }
    }

    #[test]
    fn fixed_builds_and_unaffected_lines_are_not_reported() {
        let cpu = HostCpu::new("x86_64", VBMI);
        for version in [
            "1.8.0_492",
            "11.0.29",
            "16.0.2",
            "17.0.0",
            "17.0.5+8",
            "17.0.21.1+1",
            "17.0.22",
            "21.0.13.1",
            "21.0.14+7",
            "25.0.5.1+1",
            "25.0.6",
            "27.0.1.1",
            "27.0.2",
            "28-ea",
        ] {
            assert!(affected(version, "amd64", &cpu).is_empty(), "{version}");
        }
    }

    #[test]
    fn a_vendor_build_number_does_not_make_a_fixed_build_affected() {
        let cpu = HostCpu::new("x86_64", VBMI);
        assert!(affected("17.0.21.1.2", "amd64", &cpu).is_empty());
        assert!(affected("21.0.13.1+1-LTS", "amd64", &cpu).is_empty());
    }

    #[test]
    fn a_processor_without_every_feature_is_not_affected() {
        for missing in VBMI {
            let cpu = HostCpu::new("x86_64", VBMI.into_iter().filter(|f| *f != missing));
            assert!(affected("21.0.8", "amd64", &cpu).is_empty(), "{missing}");
        }
    }

    #[test]
    fn other_architectures_are_not_affected() {
        let arm = HostCpu::new("aarch64", VBMI);
        assert!(affected("21.0.8", "aarch64", &arm).is_empty());
        let x64 = HostCpu::new("x86_64", VBMI);
        assert!(affected("21.0.8", "aarch64", &x64).is_empty());
        assert!(affected("21.0.8", "", &x64).is_empty());
    }

    #[test]
    fn a_match_names_the_advisory_and_its_fix() {
        let cpu = HostCpu::new("amd64", VBMI);
        let found = affected("21.0.8", "amd64", &cpu);
        assert_eq!(
            found[0].to_string(),
            "CVE-2026-114938 (Java4Shell), fixed in 21.0.13.1"
        );
        assert_eq!(found[0].advisory.mitigation, ["-XX:-UseBASE64Intrinsics"]);
    }
}
