//! Workload families for `anomaly run`: the seeded generators of
//! `anomaly-workload` as a runner source, and the schema their header
//! names.

use anomaly_adapters::Schema;
use anomaly_history::{Family, Header, Mop, Token};
use anomaly_runner::source::retoken_with;
use anomaly_runner::{Planned, TxnSource};
use anomaly_target::EndpointKind;
use anomaly_workload::{GenParams, Generator, POOLER, PRIMARY, Profile};
use anyhow::{Context, Result, bail};

/// Retried transactions get tokens from here up, far above anything a
/// generator hands out, so tokens stay unique.
const RETRY_TOKENS: Token = 1 << 48;

/// A workload choice: family plus, for E, the base family, and the
/// profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Workload {
    /// Family.
    pub family: Family,
    /// Family E: base family (A or D).
    pub e_base: Family,
    /// Profile: the random mix, or `skew` for A and C (ADR 0020).
    pub profile: Profile,
}

/// Parse `--profile`: `random` or `skew`.
pub fn parse_profile(s: &str) -> Result<Profile> {
    Profile::parse(s).with_context(|| format!("unknown profile {s:?}; expected random or skew"))
}

impl Workload {
    /// Parse `a` to `e`, `e-a`, `e-d` (E is E over A), and `a-skew` or
    /// `c-skew` for the skew profile.
    pub fn parse(s: &str) -> Result<Workload> {
        let lower = s.to_ascii_lowercase();
        let (name, profile) = match lower.strip_suffix("-skew") {
            Some(base) => (base, Profile::Skew),
            None => (lower.as_str(), Profile::Random),
        };
        let (family, e_base) = match name {
            "a" => (Family::A, Family::A),
            "b" => (Family::B, Family::A),
            "c" => (Family::C, Family::A),
            "d" | "list-append" => (Family::D, Family::A),
            "e" | "e-a" => (Family::E, Family::A),
            "e-d" => (Family::E, Family::D),
            _ => {
                bail!("unknown workload {s:?}; expected a, b, c, d, e, e-a, e-d, a-skew or c-skew")
            }
        };
        Workload {
            family,
            e_base,
            profile: Profile::Random,
        }
        .with_profile(profile)
    }

    /// The same workload with `profile`; `random` keeps the current one.
    /// Fails when the family does not have the profile.
    pub fn with_profile(self, profile: Profile) -> Result<Workload> {
        if profile == Profile::Random {
            return Ok(self);
        }
        if !profile.supports(self.family) {
            bail!(
                "profile {} is for families a and c, not {:?}",
                profile.label(),
                self.family
            );
        }
        Ok(Workload { profile, ..self })
    }

    /// Generator parameters (defaults, with the E base and two replicas).
    pub fn params(self) -> GenParams {
        GenParams {
            e_base: self.e_base,
            ..GenParams::default()
        }
    }

    /// A seeded generator.
    pub fn generator(self, seed: u64) -> Generator {
        // `with_profile` admits only profiles the family has; the random
        // profile is `Generator::new` itself.
        Generator::with_profile(self.family, seed, self.params(), self.profile)
            .unwrap_or_else(|| Generator::new(self.family, seed, self.params()))
    }
}

/// Every table any workload uses, for `anomaly init`: the plain and the
/// indexed variant of each family's table pair.
pub fn all_tables() -> (Vec<String>, Vec<String>) {
    let mut tables = vec!["anomaly_t0".to_string(), "anomaly_t0_ix".to_string()];
    for w in ["a", "b", "c", "d", "e"] {
        if let Ok(w) = Workload::parse(w) {
            for t in w.generator(0).table_names() {
                let plain = t.trim_end_matches("_ix").to_string();
                for n in [plain.clone(), format!("{plain}_ix")] {
                    if !tables.contains(&n) {
                        tables.push(n);
                    }
                }
            }
        }
    }
    let indexed = tables
        .iter()
        .filter(|t| t.ends_with("_ix"))
        .cloned()
        .collect();
    (tables, indexed)
}

/// Schema for a header: its tables, with its indexed set.
pub fn schema_of(h: &Header) -> Result<Schema> {
    Ok(Schema::new(&h.tables, &h.indexed)?)
}

/// Map a generator endpoint label to the target's endpoint kind.
pub fn endpoint_kind(label: &str) -> EndpointKind {
    match label {
        PRIMARY => EndpointKind::Primary,
        POOLER => EndpointKind::Pooler,
        _ => EndpointKind::Replica,
    }
}

/// A generator as a runner source. Family B hands out its setup
/// transaction first (see [`crate::gate::SetupGate`]).
pub struct GenSource {
    g: Generator,
    endpoints: Vec<EndpointKind>,
    setup: Option<Vec<Mop>>,
    next_retry: Token,
}

impl GenSource {
    /// Wrap a generator; endpoints the target lacks are dropped (the
    /// session keeps its current one).
    pub fn new(g: Generator, endpoints: Vec<EndpointKind>) -> Self {
        let setup = g.setup();
        GenSource {
            g,
            endpoints,
            setup,
            next_retry: RETRY_TOKENS,
        }
    }
}

impl TxnSource for GenSource {
    fn next(&mut self, _process: u32) -> Option<Planned> {
        if let Some(txn) = self.setup.take() {
            return Some(Planned {
                txn,
                endpoint: Some(EndpointKind::Primary),
            });
        }
        let p = self.g.next_plan();
        Some(Planned {
            txn: p.txn,
            endpoint: p
                .endpoint
                .as_deref()
                .map(endpoint_kind)
                .filter(|e| self.endpoints.contains(e)),
        })
    }

    fn retoken(&mut self, txn: &[Mop]) -> Vec<Mop> {
        retoken_with(txn, || {
            let t = self.next_retry;
            self.next_retry += 1;
            t
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_labels_tables_and_sources() {
        for s in ["a", "b", "c", "d", "e", "e-a", "e-d"] {
            assert!(Workload::parse(s).is_ok());
        }
        assert!(Workload::parse("x").is_err());
        let (tables, indexed) = all_tables();
        assert!(tables.contains(&"anomaly_b0".to_string()));
        assert!(tables.contains(&"anomaly_d0_ix".to_string()));
        assert!(indexed.iter().all(|n| n.ends_with("_ix")));
        let gen_b = Workload::parse("b").unwrap().generator(3);
        let setup = gen_b.setup().unwrap();
        let mut src = GenSource::new(gen_b, vec![EndpointKind::Primary]);
        assert_eq!(src.next(0).unwrap().txn, setup);
        let plan = src.next(1).unwrap();
        let again = src.retoken(&plan.txn);
        assert_eq!(again.len(), plan.txn.len());
        assert!(
            again
                .iter()
                .filter_map(Mop::written_token)
                .all(|t| t >= RETRY_TOKENS)
        );
        assert_eq!(endpoint_kind("pooler"), EndpointKind::Pooler);
        assert_eq!(endpoint_kind("replica-1"), EndpointKind::Replica);
        assert_eq!(endpoint_kind("primary"), EndpointKind::Primary);
        let header = Workload::parse("a").unwrap().generator(1).header();
        assert_eq!(schema_of(&header).unwrap().tables().len(), 2);
        assert_eq!(header.profile, None);
    }

    #[test]
    fn skew_profiles() {
        let w = Workload::parse("c-skew").unwrap();
        assert_eq!(w.profile, Profile::Skew);
        assert_eq!(w.generator(2).header().profile.as_deref(), Some("skew"));
        let a = Workload::parse("a").unwrap();
        assert_eq!(
            a.with_profile(Profile::Skew).unwrap().profile,
            Profile::Skew
        );
        assert_eq!(w.with_profile(Profile::Random).unwrap(), w);
        assert!(Workload::parse("b-skew").is_err());
        assert!(
            Workload::parse("d")
                .unwrap()
                .with_profile(Profile::Skew)
                .is_err()
        );
        assert_eq!(parse_profile("skew").unwrap(), Profile::Skew);
        assert!(parse_profile("hot").is_err());
        assert_eq!(Workload::parse("e-d").unwrap().profile, Profile::Random);
    }
}
