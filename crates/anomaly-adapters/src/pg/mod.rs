//! PostgreSQL adapter (tokio-postgres). Local servers connect without TLS;
//! any other host must use `sslmode=require` and is verified against the
//! webpki roots with rustls.

mod cluster;
pub mod local;
mod session;

pub use cluster::PgCluster;
pub use session::PgSession;

use crate::common::{Schema, is_local_host};
use crate::sql::Dialect;
use anomaly_target::{
    BoxFuture, Budget, Capabilities, EndpointKind, Isolation, MopKind, SENTINEL_TABLE, Session,
    Target, TargetError,
};
use std::str::FromStr;
use std::sync::Arc;
use tokio_postgres::config::{Host, SslMode};
use tokio_postgres::types::Type;
use tokio_postgres::{Client, Config, NoTls};

/// Connection strings per endpoint. Neon uses the direct, pooled and
/// replica endpoints; a local server uses the primary only.
#[derive(Clone, Default)]
pub struct PgEndpoints {
    /// Primary (direct) endpoint.
    pub primary: String,
    /// Connection pooler, if any.
    pub pooler: Option<String>,
    /// Read replica, if any.
    pub replica: Option<String>,
}

impl std::fmt::Debug for PgEndpoints {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Connection strings carry credentials and are never printed.
        f.write_str("PgEndpoints { .. }")
    }
}

/// One parsed endpoint.
pub(crate) struct Endpoint {
    pub(crate) kind: EndpointKind,
    pub(crate) config: Config,
    pub(crate) tls: bool,
}

/// A PostgreSQL target.
pub struct PgTarget {
    name: String,
    endpoints: Vec<Arc<Endpoint>>,
    schema: Arc<Schema>,
    caps: Capabilities,
    budget: Option<Budget>,
}

/// Whether every place tokio-postgres may connect to is on this machine.
/// It connects to `hostaddr` when one is set, so a loopback `host` with a
/// remote `hostaddr` is remote.
fn is_local_config(config: &Config) -> bool {
    let hosts = config.get_hosts();
    let addrs = config.get_hostaddrs();
    !(hosts.is_empty() && addrs.is_empty())
        && hosts.iter().all(|h| match h {
            Host::Tcp(name) => is_local_host(name),
            #[cfg(unix)]
            Host::Unix(_) => true,
        })
        && addrs.iter().all(std::net::IpAddr::is_loopback)
}

fn parse_endpoint(kind: EndpointKind, url: &str) -> Result<(Endpoint, bool), TargetError> {
    // The parser's error text can echo the input, so it is not forwarded.
    let config = Config::from_str(url)
        .map_err(|_| TargetError::Connection("invalid PostgreSQL connection string".into()))?;
    let local = is_local_config(&config);
    let tls = matches!(config.get_ssl_mode(), SslMode::Require);
    if !local && !tls {
        return Err(TargetError::InsecureEndpoint);
    }
    Ok((Endpoint { kind, config, tls }, !local))
}

impl PgTarget {
    /// A target over `endpoints` for the tables of `schema`. Hosted when
    /// any endpoint is not on this machine; then `budget` applies.
    pub fn new(
        name: &str,
        endpoints: &PgEndpoints,
        schema: Schema,
        budget: Option<Budget>,
    ) -> Result<Self, TargetError> {
        let mut list = Vec::new();
        let mut hosted = false;
        let pairs = [
            (EndpointKind::Primary, Some(&endpoints.primary)),
            (EndpointKind::Pooler, endpoints.pooler.as_ref()),
            (EndpointKind::Replica, endpoints.replica.as_ref()),
        ];
        for (kind, url) in pairs {
            if let Some(url) = url {
                let (ep, h) = parse_endpoint(kind, url)?;
                hosted |= h;
                list.push(Arc::new(ep));
            }
        }
        if hosted && budget.is_none() {
            return Err(TargetError::BudgetExhausted(
                "a hosted PostgreSQL target needs a budget".into(),
            ));
        }
        let caps = Capabilities {
            ops: vec![
                MopKind::R,
                MopKind::RLock,
                MopKind::Ap,
                MopKind::Mv,
                MopKind::Ins,
                MopKind::Del,
                MopKind::Pr,
                MopKind::PrLock,
                MopKind::Agg,
                MopKind::Ups,
            ],
            levels: vec![
                Isolation::ReadCommitted,
                Isolation::RepeatableRead,
                Isolation::Serializable,
            ],
            endpoints: list.iter().map(|e| e.kind).collect(),
            interactive: true,
            hosted,
        };
        Ok(PgTarget {
            name: name.to_string(),
            endpoints: list,
            schema: Arc::new(schema),
            caps,
            budget: if hosted { budget } else { None },
        })
    }

    fn endpoint(&self, kind: EndpointKind) -> Result<Arc<Endpoint>, TargetError> {
        self.endpoints
            .iter()
            .find(|e| e.kind == kind)
            .cloned()
            .ok_or_else(|| TargetError::Unsupported(format!("endpoint {kind:?} not configured")))
    }

    async fn admin(&self) -> Result<Client, TargetError> {
        connect(&*self.endpoint(EndpointKind::Primary)?).await
    }
}

/// `BEGIN` statement for an isolation level.
pub(crate) fn begin_sql(level: Isolation) -> Option<&'static str> {
    match level {
        Isolation::ReadCommitted => Some("BEGIN ISOLATION LEVEL READ COMMITTED"),
        Isolation::RepeatableRead => Some("BEGIN ISOLATION LEVEL REPEATABLE READ"),
        Isolation::Serializable => Some("BEGIN ISOLATION LEVEL SERIALIZABLE"),
        Isolation::ReadUncommitted | Isolation::Snapshot => None,
    }
}

fn tls_connector() -> Result<tokio_postgres_rustls::MakeRustlsConnect, TargetError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // The workspace selects rustls with ring. ring's provider is deprecated
    // only because it lacks post-quantum key exchange; classical TLS 1.2
    // and 1.3 with certificate verification is what Neon offers today.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| TargetError::Connection(format!("tls: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(tokio_postgres_rustls::MakeRustlsConnect::new(cfg))
}

/// Connect to one endpoint and drive its connection in the background.
pub(crate) async fn connect(ep: &Endpoint) -> Result<Client, TargetError> {
    let err = |e: tokio_postgres::Error| {
        TargetError::Connection(crate::common::redact(&session::describe(&e)))
    };
    if ep.tls {
        let (client, conn) = ep.config.connect(tls_connector()?).await.map_err(err)?;
        tokio::spawn(async move { drop(conn.await) });
        Ok(client)
    } else {
        let (client, conn) = ep.config.connect(NoTls).await.map_err(err)?;
        tokio::spawn(async move { drop(conn.await) });
        Ok(client)
    }
}

async fn exec(client: &Client, sql: &str) -> Result<(), TargetError> {
    client
        .execute_typed(sql, &[])
        .await
        .map(drop)
        .map_err(|e| TargetError::Connection(crate::common::redact(&session::describe(&e))))
}

/// Terminate every other backend whose `application_name` is `app`, as a
/// fault. Returns how many were signalled. Local targets only.
pub async fn terminate_backends(target: &PgTarget, app: &str) -> Result<u64, TargetError> {
    if target.caps.hosted {
        return Err(TargetError::Unsupported(
            "backend termination on a hosted target".into(),
        ));
    }
    let client = target.admin().await?;
    let rows = client
        .query_typed(
            "SELECT count(pg_terminate_backend(pid))::int8 FROM pg_stat_activity \
             WHERE application_name = $1 AND pid <> pg_backend_pid()",
            &[(&app, Type::TEXT)],
        )
        .await
        .map_err(|e| TargetError::Connection(session::describe(&e)))?;
    let n: i64 = rows.first().map_or(0, |r| r.get(0));
    Ok(u64::try_from(n).unwrap_or(0))
}

impl Target for PgTarget {
    fn name(&self) -> &str {
        &self.name
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn budget(&self) -> Option<&Budget> {
        self.budget.as_ref()
    }

    fn init<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let client = self.admin().await?;
            for t in tables {
                for sql in Dialect::Postgres.create_table(t, self.schema.is_indexed(t)) {
                    exec(&client, &sql).await?;
                }
            }
            exec(&client, &Dialect::Postgres.create_sentinel()).await
        })
    }

    fn has_sentinel(&self) -> BoxFuture<'_, Result<bool, TargetError>> {
        Box::pin(async move {
            let client = self.admin().await?;
            let rows = client
                .query_typed(
                    "SELECT count(*)::int8 FROM information_schema.tables \
                     WHERE table_schema = current_schema() AND table_name = $1",
                    &[(&SENTINEL_TABLE, Type::TEXT)],
                )
                .await
                .map_err(|e| TargetError::Connection(session::describe(&e)))?;
            Ok(rows.first().is_some_and(|r| r.get::<_, i64>(0) > 0))
        })
    }

    fn connect(
        &self,
        endpoint: EndpointKind,
    ) -> BoxFuture<'_, Result<Box<dyn Session>, TargetError>> {
        Box::pin(async move {
            let ep = self.endpoint(endpoint)?;
            let s = PgSession::open(ep, Arc::clone(&self.schema)).await?;
            Ok(Box::new(s) as Box<dyn Session>)
        })
    }

    fn teardown<'a>(&'a self, tables: &'a [String]) -> BoxFuture<'a, Result<(), TargetError>> {
        Box::pin(async move {
            Schema::check_names(tables)?;
            let client = self.admin().await?;
            for t in tables {
                exec(&client, &Dialect::Postgres.drop_table(t)).await?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Schema {
        Schema::new(&["anomaly_t".into()], &[]).unwrap()
    }

    #[test]
    fn tls_rules() {
        let local = PgEndpoints {
            primary: "postgres://u:p@127.0.0.1:5432/db".into(),
            ..PgEndpoints::default()
        };
        let t = PgTarget::new("pg", &local, schema(), None).unwrap();
        assert!(!t.capabilities().hosted);
        assert!(t.budget().is_none());
        assert_eq!(format!("{local:?}"), "PgEndpoints { .. }");
        let insecure = PgEndpoints {
            primary: "postgres://u:p@db.example.com/db".into(),
            ..PgEndpoints::default()
        };
        assert!(matches!(
            PgTarget::new("neon", &insecure, schema(), None),
            Err(TargetError::InsecureEndpoint)
        ));
        let prefer = PgEndpoints {
            primary: "postgres://u:p@db.example.com/db?sslmode=prefer".into(),
            ..PgEndpoints::default()
        };
        assert!(matches!(
            PgTarget::new("neon", &prefer, schema(), None),
            Err(TargetError::InsecureEndpoint)
        ));
        let hosted = PgEndpoints {
            primary: "postgres://u:p@db.example.com/db?sslmode=require".into(),
            pooler: Some("postgres://u:p@db-pooler.example.com/db?sslmode=require".into()),
            replica: Some("postgres://u:p@localhost/db".into()),
        };
        assert!(matches!(
            PgTarget::new("neon", &hosted, schema(), None),
            Err(TargetError::BudgetExhausted(_))
        ));
        let t = PgTarget::new("neon", &hosted, schema(), Some(crate::budgets::neon())).unwrap();
        assert!(t.capabilities().hosted);
        assert!(t.budget().is_some());
        assert_eq!(t.capabilities().endpoints.len(), 3);
        let bad = PgEndpoints {
            primary: "postgres://u:secret@[bad".into(),
            ..PgEndpoints::default()
        };
        match PgTarget::new("x", &bad, schema(), None) {
            Err(e) => assert!(!e.to_string().contains("secret")),
            Ok(_) => panic!("accepted a malformed URL"),
        }
        assert!(tls_connector().is_ok());
    }

    #[test]
    fn hostaddr_decides_locality() {
        let one = |url: &str| PgEndpoints {
            primary: url.into(),
            ..PgEndpoints::default()
        };
        // tokio-postgres connects to hostaddr, not host: this is remote.
        let remote = one("postgres://u:pw@localhost/db?hostaddr=203.0.113.5");
        assert!(matches!(
            PgTarget::new("pg", &remote, schema(), None),
            Err(TargetError::InsecureEndpoint)
        ));
        let remote_tls = one("postgres://u:pw@localhost/db?hostaddr=203.0.113.5&sslmode=require");
        assert!(matches!(
            PgTarget::new("pg", &remote_tls, schema(), None),
            Err(TargetError::BudgetExhausted(_))
        ));
        let t = PgTarget::new("neon", &remote_tls, schema(), Some(crate::budgets::neon())).unwrap();
        assert!(t.capabilities().hosted && t.budget().is_some());
        // One remote address among loopback ones is enough.
        let mixed =
            one("host=localhost,localhost hostaddr=127.0.0.1,198.51.100.7 user=u dbname=db");
        assert!(matches!(
            PgTarget::new("pg", &mixed, schema(), None),
            Err(TargetError::InsecureEndpoint)
        ));
        for local in [
            "postgres://u:pw@localhost/db?hostaddr=127.0.0.1",
            "postgres://u:pw@localhost/db?hostaddr=::1",
            "host=/tmp user=u dbname=db",
        ] {
            let t = PgTarget::new("pg", &one(local), schema(), None).unwrap();
            assert!(!t.capabilities().hosted, "{local}");
        }
        let remote_host = one("postgres://u:pw@db.example.com/db?hostaddr=127.0.0.1");
        assert!(matches!(
            PgTarget::new("pg", &remote_host, schema(), None),
            Err(TargetError::InsecureEndpoint)
        ));
    }

    #[test]
    fn levels() {
        assert!(
            begin_sql(Isolation::RepeatableRead)
                .unwrap()
                .contains("REPEATABLE")
        );
        assert!(begin_sql(Isolation::Snapshot).is_none());
        assert!(begin_sql(Isolation::ReadUncommitted).is_none());
    }
}
