//! `ax agent economics` and `ax agent optimize`.

use crate::commands::resolve_project_root;

pub async fn run_economics(
    path: Option<String>,
    session: Option<String>,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let db = root.join(".ax").join("ax.db");
    let (currency, usd_per_eur) = display_currency(&root);
    match ax_pi::read_economics(&db, session.as_deref(), currency, usd_per_eur).await {
        Ok((text, value)) => print_report(json, &text, &value),
        Err(err) => {
            eprintln!("AX_PI_INTEGRATION_ERROR {err}");
            if json {
                println!("{}", serde_json::json!({ "degraded": true }));
            }
        }
    }
    Ok(())
}

pub async fn run_optimize(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let db = root.join(".ax").join("ax.db");
    match ax_pi::read_advice(&db, &root.display().to_string()).await {
        Ok((text, value, call_log_error)) => {
            if let Some(err) = call_log_error {
                eprintln!("The call log could not be read ({err}); only stored advice is shown.");
            }
            print_report(json, &text, &value)
        }
        Err(err) => {
            eprintln!("AX_PI_INTEGRATION_ERROR {err}");
            if json {
                println!("{}", serde_json::json!({ "degraded": true }));
            }
        }
    }
    Ok(())
}

fn display_currency(root: &std::path::Path) -> (&'static str, Option<f64>) {
    let settings = ax_usage::load_settings(Some(root));
    let label = match settings.currency {
        ax_usage::Currency::Eur => "EUR",
        ax_usage::Currency::Usd => "USD",
    };
    (label, settings.usd_per_eur)
}

fn print_report(json: bool, text: &str, value: &serde_json::Value) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
        );
    } else {
        println!("{text}");
    }
}
