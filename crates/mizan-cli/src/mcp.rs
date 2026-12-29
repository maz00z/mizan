use crate::{
    CliError, LeasePolicyArg, PurificationMethodArg, PurifyInputs, build_verdicts_from_snapshots,
    evaluate_snapshots_matrix, execute_purify, explain_ticker_in_snapshots, load_overlays_dir,
    load_single_snapshot_file, load_snapshots_file, load_standards_dir, parse_decimal_map_value,
    parse_lots_value, parse_snapshots_value, parse_verdicts_value, render, select_standard,
};
use mizan_core::eval::evaluate_matrix;
use mizan_core::types::{EvalOptions, FilingSnapshot, LeasePolicy, PurificationMethod};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const SERVER_NAME: &str = "mizan";
const SERVER_VERSION: &str = "0.1.0";

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub(crate) fn run_stdio_server<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
) -> Result<(), CliError> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = handle_line(trimmed) {
            serde_json::to_writer(&mut writer, &response)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn handle_line(raw: &str) -> Option<JsonRpcResponse> {
    let req: JsonRpcRequest = match serde_json::from_str(raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            return Some(JsonRpcResponse::err(
                Value::Null,
                -32700,
                format!("parse error: {err}"),
            ));
        }
    };

    let id = req.id?;

    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, tools_list_payload()),
        "tools/call" => JsonRpcResponse::ok(id, handle_tools_call(&req.params)),
        other => JsonRpcResponse::err(id, -32601, format!("method not found: {other}")),
    };
    Some(response)
}

fn tools_list_payload() -> Value {
    json!({
        "tools": [
            {
                "name": "mizan_screen_snapshot",
                "description": "Read-only: screen a single FilingSnapshot (inline JSON or file path) against configured Shariah standard YAMLs and optional overlays. Returns exact Decimal ratios, provenance locators, BLAKE3 hashes, and Markdown summary.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "snapshot": { "type": "object", "description": "Inline FilingSnapshot JSON object." },
                        "snapshot_path": { "type": "string", "description": "Path to a FilingSnapshot JSON file." },
                        "rules_dir": { "type": "string", "description": "Directory of standard YAML manifests (default: rules)." },
                        "overlays_dir": { "type": "string", "description": "Optional directory of ethical/custom overlay YAML manifests." },
                        "standard_id": { "type": "string", "description": "Optional standard ID filter to evaluate a single standard." },
                        "lease_policy": { "type": "string", "enum": ["inclusive", "exclusive"], "description": "IFRS 16 / ASC 842 lease policy (default: inclusive)." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "mizan_compare_standards",
                "description": "Read-only: evaluate one or more FilingSnapshots across all configured Shariah standards and overlays to build a Divergence Matrix.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "snapshots": { "type": ["array", "object"], "description": "Inline array of FilingSnapshots or a single FilingSnapshot object." },
                        "snapshots_path": { "type": "string", "description": "Path to a JSON file containing FilingSnapshots." },
                        "rules_dir": { "type": "string", "description": "Directory of standard YAML manifests (default: rules)." },
                        "overlays_dir": { "type": "string", "description": "Optional directory of ethical/custom overlay YAML manifests." },
                        "lease_policy": { "type": "string", "enum": ["inclusive", "exclusive"], "description": "IFRS 16 / ASC 842 lease policy (default: inclusive)." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "mizan_explain_divergence",
                "description": "Read-only: return a complete per-rule, per-standard audit breakdown (observed ratios, thresholds, PDF locator provenance, doubtful reasons, and BLAKE3 hashes) for a single ticker.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "snapshots": { "type": ["array", "object"], "description": "Inline array of FilingSnapshots or a single FilingSnapshot object." },
                        "snapshots_path": { "type": "string", "description": "Path to a JSON file containing FilingSnapshots." },
                        "ticker": { "type": "string", "description": "Ticker symbol to explain (case-insensitive)." },
                        "rules_dir": { "type": "string", "description": "Directory of standard YAML manifests (default: rules)." },
                        "overlays_dir": { "type": "string", "description": "Optional directory of ethical/custom overlay YAML manifests." },
                        "lease_policy": { "type": "string", "enum": ["inclusive", "exclusive"], "description": "IFRS 16 / ASC 842 lease policy (default: inclusive)." }
                    },
                    "required": ["ticker"],
                    "additionalProperties": false
                }
            },
            {
                "name": "mizan_compute_purification",
                "description": "Read-only: compute per-lot Dividend-Ratio and AAOIFI SS 21 Holding-Based purification totals in exact Decimal arithmetic from LotPurificationInput[] or lotkit PortfolioState JSON.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "lots": { "type": ["array", "object"], "description": "Inline LotPurificationInput[] or lotkit PortfolioState JSON." },
                        "lots_path": { "type": "string", "description": "Path to LotPurificationInput[] or lotkit PortfolioState JSON file." },
                        "verdicts": { "type": ["object", "array"], "description": "Inline `{ticker: StandardVerdict}` map or DivergenceRow JSON." },
                        "verdicts_path": { "type": "string", "description": "Path to verdicts JSON file." },
                        "snapshots": { "type": ["array", "object"], "description": "Inline FilingSnapshots (alternative to verdicts; evaluated with rules_dir)." },
                        "snapshots_path": { "type": "string", "description": "Path to FilingSnapshots JSON file." },
                        "rules_dir": { "type": "string", "description": "Directory of standard YAML manifests (default: rules)." },
                        "standard_id": { "type": "string", "description": "Optional standard ID to select (defaults to AAOIFI if present)." },
                        "lease_policy": { "type": "string", "enum": ["inclusive", "exclusive"], "description": "IFRS 16 / ASC 842 lease policy when evaluating snapshots (default: inclusive)." },
                        "fy": { "type": "string", "description": "Financial year (e.g. FY2025-26) when converting lotkit PortfolioState." },
                        "dividends": { "type": "object", "description": "Optional inline `{ticker: total_div_base}` map for lotkit dividend allocation." },
                        "dividends_path": { "type": "string", "description": "Optional path to `{ticker: total_div_base}` JSON file." },
                        "fx": { "type": "object", "description": "Optional inline `{currency: rate_to_base}` FX map." },
                        "fx_path": { "type": "string", "description": "Optional path to `{currency: rate_to_base}` FX JSON file." },
                        "method": { "type": "string", "enum": ["dividend-ratio", "holding-based", "both"], "description": "Purification method (default: both)." },
                        "base_currency": { "type": "string", "description": "Base reporting currency code (default: AUD)." }
                    },
                    "additionalProperties": false
                }
            }
        ]
    })
}

fn tool_ok(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned());
    json!({
        "content": [
            {
                "type": "text",
                "text": text
            }
        ],
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    let err_json = json!({ "error": message.into() });
    let text =
        serde_json::to_string(&err_json).unwrap_or_else(|_| "{\"error\":\"internal\"}".to_owned());
    json!({
        "content": [
            {
                "type": "text",
                "text": text
            }
        ],
        "isError": true
    })
}

fn handle_tools_call(params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return tool_err("missing required field 'name' in tools/call params");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return tool_err("field 'arguments' must be a JSON object");
    }

    let result = match name {
        "mizan_screen_snapshot" => call_screen_snapshot(&args),
        "mizan_compare_standards" => call_compare_standards(&args),
        "mizan_explain_divergence" => call_explain_divergence(&args),
        "mizan_compute_purification" => call_compute_purification(&args),
        other => Err(CliError::InvalidInput(format!("unknown tool '{other}'"))),
    };

    match result {
        Ok(payload) => tool_ok(payload),
        Err(err) => tool_err(err.to_string()),
    }
}

fn opt_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, CliError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Some(_) => Err(CliError::InvalidInput(format!(
            "argument '{key}' must be a string"
        ))),
    }
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, CliError> {
    opt_str(args, key)?
        .ok_or_else(|| CliError::InvalidInput(format!("missing required string argument '{key}'")))
}

fn opt_path(args: &Value, key: &str) -> Result<Option<PathBuf>, CliError> {
    Ok(opt_str(args, key)?.map(PathBuf::from))
}

fn rules_dir_arg(args: &Value) -> Result<PathBuf, CliError> {
    Ok(opt_path(args, "rules_dir")?.unwrap_or_else(|| PathBuf::from("rules")))
}

fn lease_policy_arg(args: &Value) -> Result<LeasePolicy, CliError> {
    match opt_str(args, "lease_policy")? {
        Some(raw) => Ok(LeasePolicyArg::parse_str(raw)?.into()),
        None => Ok(LeasePolicy::Inclusive),
    }
}

fn read_json_file(path: &Path) -> Result<Value, CliError> {
    let raw = fs::read_to_string(path).map_err(|source| CliError::ReadFile {
        path: path.display().to_string(),
        source,
    })?;
    Ok(serde_json::from_str(&raw)?)
}

fn load_snapshots_from_args(args: &Value) -> Result<Vec<FilingSnapshot>, CliError> {
    if let Some(inline) = args.get("snapshots")
        && !inline.is_null()
    {
        return parse_snapshots_value(inline.clone());
    }
    if let Some(path) = opt_path(args, "snapshots_path")? {
        return load_snapshots_file(&path);
    }
    Err(CliError::InvalidInput(
        "provide either 'snapshots' (inline JSON) or 'snapshots_path' (file path)".to_owned(),
    ))
}

fn load_single_snapshot_from_args(args: &Value) -> Result<FilingSnapshot, CliError> {
    if let Some(inline) = args.get("snapshot")
        && !inline.is_null()
    {
        return Ok(serde_json::from_value(inline.clone())?);
    }
    if let Some(path) = opt_path(args, "snapshot_path")? {
        return load_single_snapshot_file(&path);
    }
    Err(CliError::InvalidInput(
        "provide either 'snapshot' (inline JSON object) or 'snapshot_path' (file path)".to_owned(),
    ))
}

fn call_screen_snapshot(args: &Value) -> Result<Value, CliError> {
    let snap = load_single_snapshot_from_args(args)?;
    let rules_dir = rules_dir_arg(args)?;
    let overlays_dir = opt_path(args, "overlays_dir")?;
    let lease_policy = lease_policy_arg(args)?;
    let standard_id = opt_str(args, "standard_id")?;

    let all_standards = load_standards_dir(&rules_dir)?;
    let standards = match standard_id {
        Some(id) => vec![select_standard(&all_standards, Some(id))?.clone()],
        None => all_standards,
    };
    let overlays = load_overlays_dir(overlays_dir.as_deref())?;
    let opts = EvalOptions {
        lease_policy,
        history: None,
    };
    let row = evaluate_matrix(&standards, &overlays, &snap, &opts)?;
    let markdown = render::render_matrix_markdown(std::slice::from_ref(&row));
    Ok(json!({
        "row": row,
        "markdown": markdown
    }))
}

fn call_compare_standards(args: &Value) -> Result<Value, CliError> {
    let snaps = load_snapshots_from_args(args)?;
    let rules_dir = rules_dir_arg(args)?;
    let overlays_dir = opt_path(args, "overlays_dir")?;
    let lease_policy = lease_policy_arg(args)?;

    let rows =
        evaluate_snapshots_matrix(&snaps, &rules_dir, overlays_dir.as_deref(), lease_policy)?;
    let markdown = render::render_matrix_markdown(&rows);
    Ok(json!({
        "rows": rows,
        "markdown": markdown
    }))
}

fn call_explain_divergence(args: &Value) -> Result<Value, CliError> {
    let snaps = load_snapshots_from_args(args)?;
    let ticker = req_str(args, "ticker")?;
    let rules_dir = rules_dir_arg(args)?;
    let overlays_dir = opt_path(args, "overlays_dir")?;
    let lease_policy = lease_policy_arg(args)?;

    let row = explain_ticker_in_snapshots(
        &snaps,
        ticker,
        &rules_dir,
        overlays_dir.as_deref(),
        lease_policy,
    )?;
    let markdown = render::render_explain_markdown(&row);
    Ok(json!({
        "row": row,
        "markdown": markdown
    }))
}

fn load_optional_decimal_map(
    args: &Value,
    inline_key: &str,
    path_key: &str,
) -> Result<BTreeMap<String, Decimal>, CliError> {
    if let Some(inline) = args.get(inline_key)
        && !inline.is_null()
    {
        return parse_decimal_map_value(inline.clone());
    }
    if let Some(path) = opt_path(args, path_key)? {
        let val = read_json_file(&path)?;
        return parse_decimal_map_value(val);
    }
    Ok(BTreeMap::new())
}

fn call_compute_purification(args: &Value) -> Result<Value, CliError> {
    let standard_id = opt_str(args, "standard_id")?;
    let lease_policy = lease_policy_arg(args)?;
    let method: PurificationMethod = match opt_str(args, "method")? {
        Some(raw) => PurificationMethodArg::parse_str(raw)?.into(),
        None => PurificationMethod::Both,
    };
    let base_currency = opt_str(args, "base_currency")?.unwrap_or("AUD");
    let fy = opt_str(args, "fy")?;

    let inputs = if let Some(inline_verdicts) = args.get("verdicts")
        && !inline_verdicts.is_null()
    {
        PurifyInputs {
            verdicts_by_ticker: parse_verdicts_value(inline_verdicts.clone(), standard_id)?,
            currency_by_ticker: BTreeMap::new(),
        }
    } else if let Some(v_path) = opt_path(args, "verdicts_path")? {
        let val = read_json_file(&v_path)?;
        PurifyInputs {
            verdicts_by_ticker: parse_verdicts_value(val, standard_id)?,
            currency_by_ticker: BTreeMap::new(),
        }
    } else {
        let snaps = load_snapshots_from_args(args)?;
        let rules_dir = rules_dir_arg(args)?;
        build_verdicts_from_snapshots(&snaps, &rules_dir, standard_id, lease_policy)?
    };

    let dividends = load_optional_decimal_map(args, "dividends", "dividends_path")?;
    let fx = load_optional_decimal_map(args, "fx", "fx_path")?;

    let lots_val = if let Some(inline_lots) = args.get("lots")
        && !inline_lots.is_null()
    {
        inline_lots.clone()
    } else if let Some(l_path) = opt_path(args, "lots_path")? {
        read_json_file(&l_path)?
    } else {
        return Err(CliError::InvalidInput(
            "provide either 'lots' (inline JSON) or 'lots_path' (file path)".to_owned(),
        ));
    };

    let lots = parse_lots_value(
        lots_val,
        fy,
        &dividends,
        &inputs.currency_by_ticker,
        &fx,
        base_currency,
    )?;

    let report = execute_purify(&lots, &inputs.verdicts_by_ticker, method, base_currency)?;
    let markdown = render::render_purification_markdown(&report);
    Ok(json!({
        "report": report,
        "markdown": markdown
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn repo_path(rel: &str) -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join(rel)
            .display()
            .to_string()
    }

    fn run_lines(lines: &[Value]) -> Vec<Value> {
        let mut input = String::new();
        for l in lines {
            input.push_str(&serde_json::to_string(l).expect("serialize request"));
            input.push('\n');
        }
        let mut output = Vec::new();
        run_stdio_server(Cursor::new(input.as_bytes()), &mut output).expect("run server");
        let text = String::from_utf8(output).expect("utf8 output");
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("valid json response"))
            .collect()
    }

    fn sample_snapshot_json() -> Value {
        json!({
            "ticker": "TESTCO",
            "company_name": "Test Industrial Corp",
            "exchange": "NASDAQ",
            "currency": "USD",
            "fiscal_period": "FY2025",
            "filing_date": "2025-12-31",
            "source": "SEC EDGAR 10-K",
            "industry": "industrial-machinery",
            "business_summary": "Manufactures industrial pumps and valves.",
            "facts": {
                "total_interest_bearing_debt": "250000000",
                "ifrs16_lease_liabilities": "50000000",
                "cash_and_sti": "120000000",
                "non_interest_cash": "40000000",
                "accounts_receivable": "90000000",
                "total_assets": "1200000000",
                "market_cap": "1000000000",
                "market_cap_24m_avg": "980000000",
                "market_cap_36m_avg": "950000000",
                "total_revenue": "500000000",
                "non_permissible_activity_revenue": "2000000",
                "interest_income_operating": "1000000",
                "interest_income_non_operating": "2000000",
                "diluted_shares": "100000000"
            },
            "unverified_flags": [],
            "provenance_notes": {},
            "interest_excluded_from_activity_revenue": true
        })
    }

    #[test]
    fn mcp_lifecycle_and_all_four_read_only_tools() {
        let rules_dir = repo_path("rules");
        let snap = sample_snapshot_json();
        let lotkit_state = json!({
            "base_currency": "AUD",
            "open_parcels": [
                {
                    "parcel_id": "LOT-01",
                    "symbol": "TESTCO",
                    "platform": "Stake",
                    "acquired_date": "2025-07-01",
                    "original_units": "100",
                    "remaining_units": "100",
                    "cost_base_base": "10000.00",
                    "cumulative_amit_adj_base": "0",
                    "cumulative_roc_base": "0",
                    "source_event_id": "EV-1"
                }
            ],
            "closed_parcels": [],
            "realised_events": [],
            "fy_summaries": {},
            "drp_residual_cash_base": {}
        });

        let responses = run_lines(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "mizan_screen_snapshot",
                    "arguments": {
                        "snapshot": snap,
                        "rules_dir": rules_dir,
                        "lease_policy": "inclusive"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "mizan_compare_standards",
                    "arguments": {
                        "snapshots": [snap],
                        "rules_dir": rules_dir,
                        "lease_policy": "exclusive"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "mizan_explain_divergence",
                    "arguments": {
                        "snapshots": [snap],
                        "ticker": "testco",
                        "rules_dir": rules_dir
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "mizan_compute_purification",
                    "arguments": {
                        "snapshots": [snap],
                        "rules_dir": rules_dir,
                        "lots": lotkit_state,
                        "fy": "FY2025-26",
                        "dividends": { "TESTCO": "200.00" },
                        "fx": { "USD": "1.50" },
                        "method": "both",
                        "base_currency": "AUD"
                    }
                }
            }),
        ]);

        assert_eq!(responses.len(), 6);
        assert_eq!(responses[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(responses[0]["result"]["serverInfo"]["name"], "mizan");
        assert_eq!(responses[0]["result"]["serverInfo"]["version"], "0.1.0");

        let tools = responses[1]["result"]["tools"]
            .as_array()
            .expect("tools array");
        assert_eq!(tools.len(), 4);

        for resp in &responses[2..6] {
            assert_eq!(resp["result"]["isError"], false, "unexpected error: {resp}");
        }

        let screen_text = responses[2]["result"]["content"][0]["text"]
            .as_str()
            .expect("screen text");
        let screen_json: Value = serde_json::from_str(screen_text).expect("screen json");
        assert_eq!(screen_json["row"]["ticker"], "TESTCO");
        assert!(
            screen_json["markdown"]
                .as_str()
                .expect("md")
                .contains("not a fatwa")
        );

        let explain_text = responses[4]["result"]["content"][0]["text"]
            .as_str()
            .expect("explain text");
        let explain_json: Value = serde_json::from_str(explain_text).expect("explain json");
        assert!(
            explain_json["markdown"]
                .as_str()
                .expect("md")
                .contains("TESTCO")
        );

        let purify_text = responses[5]["result"]["content"][0]["text"]
            .as_str()
            .expect("purify text");
        let purify_json: Value = serde_json::from_str(purify_text).expect("purify json");
        assert_eq!(purify_json["report"]["base_currency"], "AUD");
        assert_eq!(
            purify_json["report"]["total_dividend_method_base"],
            "2.0000"
        );
        assert_eq!(purify_json["report"]["total_holding_method_base"], "7.5000");
    }

    #[test]
    fn mcp_errors_are_structured_and_never_panic() {
        let mut out = Vec::new();
        let raw = concat!(
            "not-json\n",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"unknown/method\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"mizan_screen_snapshot\",\"arguments\":{\"snapshot_path\":\"/nonexistent/snap.json\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"nonexistent_tool\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"mizan_explain_divergence\",\"arguments\":{\"snapshots\":[],\"ticker\":\"MISSING\"}}}\n"
        );
        run_stdio_server(Cursor::new(raw.as_bytes()), &mut out).expect("server ok");
        let text = String::from_utf8(out).expect("utf8");
        let resps: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        assert_eq!(resps.len(), 5);
        assert_eq!(resps[0]["error"]["code"], -32700);
        assert_eq!(resps[1]["error"]["code"], -32601);
        assert_eq!(resps[2]["result"]["isError"], true);
        assert_eq!(resps[3]["result"]["isError"], true);
        assert_eq!(resps[4]["result"]["isError"], true);
    }
}
