//! 11-E: the previous build (7938f5bc) opens a store that the current build
//! upgraded. Usage: open_upgraded <upgraded.db> <scratch dir>
use ax_orchestrator::{ensure_schema, runs, schedule, Registry};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let open = |path: &str, create: bool| {
        SqlitePoolOptions::new().max_connections(2).connect_with(
            SqliteConnectOptions::new().filename(path).create_if_missing(create),
        )
    };
    let pool = open(&args[1], false).await.expect("open");
    let global = open(&format!("{}/global.db", args[2]), true).await.expect("global");
    println!("ensure_schema: {:?}", ensure_schema(&pool).await);
    match runs::list_runs(&pool, None, None, 100).await {
        Ok(list) => {
            let mut seen: Vec<String> = list.iter().map(|r| format!("{}={}", r.id, r.state.as_str())).collect();
            seen.sort();
            println!("list_runs: ok {} {:?}", list.len(), seen);
        }
        Err(e) => println!("list_runs: error {e}"),
    }
    for id in ["r-done", "r-lost", "r-next", "r-wait"] {
        match runs::get_run(&pool, id).await {
            Ok(run) => println!("get_run {id}: ok state={} cost={:?}", run.state.as_str(), run.cost_usd),
            Err(e) => println!("get_run {id}: error {e}"),
        }
    }
    match runs::logs(&pool, "r-done", 0).await {
        Ok(lines) => println!("logs r-done: ok {}", lines.len()),
        Err(e) => println!("logs r-done: error {e}"),
    }
    match schedule::list(&pool).await {
        Ok(list) => println!("schedule::list: ok {:?}", list.iter().map(|s| (s.schedule.id.clone(), s.enabled, s.next_run_at)).collect::<Vec<_>>()),
        Err(e) => println!("schedule::list: error {e}"),
    }
    let registry = Registry::new(global, Some(pool.clone()));
    match registry.list(true).await {
        Ok(list) => {
            let mut ids: Vec<String> = list.iter().map(|a| a.definition.id.clone()).collect();
            ids.sort();
            println!("registry.list: ok {ids:?}");
        }
        Err(e) => println!("registry.list: error {e}"),
    }
    let audit: Result<i64, _> = sqlx::query_scalar("SELECT COUNT(*) FROM orch_audit").fetch_one(&pool).await;
    println!("audit rows: {audit:?}");
}
