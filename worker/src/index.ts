export interface Env {
  ASSETS?: Fetcher;
}

type Verdict = "compliant" | "non_compliant" | "doubtful";
type LeasePolicy = "inclusive" | "exclusive";

interface RuleEvaluation {
  rule_id: string;
  name: string;
  verdict: Verdict;
  observed_value: string | null;
  threshold: string;
  provenance_ref: string;
  provenance_locator: string | null;
  reason: string;
}

interface StandardVerdict {
  standard_id: string;
  standard_name: string;
  standard_version: string;
  verdict: Verdict;
  ratio_results: RuleEvaluation[];
  business_exclusion_hits: string[];
  doubtful_reasons: string[];
  purification_ratio: string | null;
  non_compliant_income_per_share: string | null;
  manifest_blake3: string;
  snapshot_blake3: string;
}

interface OverlayVerdict {
  overlay_id: string;
  overlay_name: string;
  passed: boolean;
  hits: string[];
}

interface DivergenceRow {
  ticker: string;
  company_name: string;
  exchange: string;
  fiscal_period: string;
  lease_policy: LeasePolicy;
  standards: Record<string, StandardVerdict>;
  overlays: OverlayVerdict[];
  standards_agree: boolean;
  divergence_summary: string;
}

interface CompanyMeta {
  source: string;
  source_url: string | null;
  filing_date: string;
  fiscal_period: string;
  industry: string;
  currency: string;
  unverified_flags: string[];
  facts: Record<string, string>;
  provenance_notes: Record<string, string>;
}

interface MatrixBundle {
  schema_version: string;
  generated_at: string;
  company_count: number;
  sha256: string;
  companies: Record<string, CompanyMeta>;
  matrix: {
    inclusive: DivergenceRow[];
    exclusive: DivergenceRow[];
  };
}

interface JsonRpcRequest {
  jsonrpc?: string;
  id?: string | number | null;
  method?: string;
  params?: Record<string, unknown>;
}

const RAW_BASE_PRIMARY =
  "https://raw.githubusercontent.com/maz00z/mizan/main";
const RAW_BASE_FALLBACK =
  "https://raw.githubusercontent.com/maz00z/mizan/feat/edge-mcp-and-edgar";
const BUNDLE_CACHE_KEY = "https://mizan-internal.cache/public_matrix_bundle.json";
const BUNDLE_TTL_SECONDS = 3600;
const MCP_PROTOCOL_VERSION = "2024-11-05";

const STATIC_ASSETS: Record<string, { file: string; contentType: string }> = {
  "/": { file: "worker/public/index.html", contentType: "text/html; charset=utf-8" },
  "/index.html": { file: "worker/public/index.html", contentType: "text/html; charset=utf-8" },
  "/styles.css": { file: "worker/public/styles.css", contentType: "text/css; charset=utf-8" },
  "/app.js": { file: "worker/public/app.js", contentType: "application/javascript; charset=utf-8" },
};

async function fetchRawWithFallback(relPath: string): Promise<Response> {
  const opts = { headers: { "User-Agent": "mizan-edge/0.1.1 (+https://mizan.mazen.au)" } };
  let upstream = await fetch(`${RAW_BASE_PRIMARY}/${relPath}`, opts);
  if (!upstream.ok) {
    upstream = await fetch(`${RAW_BASE_FALLBACK}/${relPath}`, opts);
  }
  return upstream;
}

async function serveStaticAsset(pathname: string, ctx: ExecutionContext): Promise<Response> {
  const entry = STATIC_ASSETS[pathname];
  if (!entry) {
    return new Response("Not found", { status: 404 });
  }
  const cache = caches.default;
  const cacheKey = new Request(`https://mizan-internal.cache/asset/${entry.file}`, { method: "GET" });
  const cached = await cache.match(cacheKey);
  if (cached) {
    return cached;
  }
  const upstream = await fetchRawWithFallback(entry.file);
  if (!upstream.ok) {
    return new Response(`Asset unavailable (HTTP ${upstream.status})`, { status: 502 });
  }
  const body = await upstream.text();
  const resp = new Response(body, {
    status: 200,
    headers: {
      "Content-Type": entry.contentType,
      "Cache-Control": `public, max-age=${BUNDLE_TTL_SECONDS}`,
      "X-Content-Type-Options": "nosniff",
    },
  });
  ctx.waitUntil(cache.put(cacheKey, resp.clone()));
  return resp;
}

const CORS_HEADERS: Record<string, string> = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type, Accept, Mcp-Session-Id",
};

let memBundle: { bundle: MatrixBundle; expiresAt: number } | null = null;

function isValidBundle(data: unknown): data is MatrixBundle {
  if (!data || typeof data !== "object") return false;
  const candidate = data as Partial<MatrixBundle>;
  return (
    typeof candidate.generated_at === "string" &&
    typeof candidate.company_count === "number" &&
    typeof candidate.companies === "object" &&
    candidate.companies !== null &&
    typeof candidate.matrix === "object" &&
    candidate.matrix !== null &&
    Array.isArray(candidate.matrix.inclusive) &&
    Array.isArray(candidate.matrix.exclusive)
  );
}

async function fetchBundle(ctx: ExecutionContext): Promise<MatrixBundle> {
  const now = Date.now();
  if (memBundle && now < memBundle.expiresAt) {
    return memBundle.bundle;
  }

  const cache = caches.default;
  const cacheKey = new Request(BUNDLE_CACHE_KEY, { method: "GET" });
  const cached = await cache.match(cacheKey);
  if (cached) {
    const parsed: unknown = await cached.json();
    if (isValidBundle(parsed)) {
      memBundle = { bundle: parsed, expiresAt: now + BUNDLE_TTL_SECONDS * 1000 };
      return parsed;
    }
  }

  const upstream = await fetchRawWithFallback("examples/public_matrix_bundle.json");
  if (!upstream.ok) {
    throw new Error(`Failed to fetch public_matrix_bundle.json (HTTP ${upstream.status})`);
  }

  const text = await upstream.text();
  const parsed: unknown = JSON.parse(text);
  if (!isValidBundle(parsed)) {
    throw new Error("Upstream public_matrix_bundle.json failed schema validation");
  }

  const toCache = new Response(text, {
    status: 200,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": `public, max-age=${BUNDLE_TTL_SECONDS}`,
    },
  });
  ctx.waitUntil(cache.put(cacheKey, toCache));
  memBundle = { bundle: parsed, expiresAt: now + BUNDLE_TTL_SECONDS * 1000 };
  return parsed;
}

function jsonResp(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      ...CORS_HEADERS,
    },
  });
}

function parseLeasePolicy(raw: string | null | undefined): LeasePolicy {
  return raw?.toLowerCase() === "exclusive" ? "exclusive" : "inclusive";
}

function rowsForPolicy(bundle: MatrixBundle, policy: LeasePolicy): DivergenceRow[] {
  return policy === "exclusive" ? bundle.matrix.exclusive : bundle.matrix.inclusive;
}

function searchCompanies(
  bundle: MatrixBundle,
  query: string,
  policy: LeasePolicy,
): Array<{ row: DivergenceRow; meta: CompanyMeta | null }> {
  const q = query.trim().toLowerCase();
  const rows = rowsForPolicy(bundle, policy);
  const scored: Array<{ score: number; row: DivergenceRow; meta: CompanyMeta | null }> = [];
  for (const row of rows) {
    const meta = bundle.companies[row.ticker] ?? null;
    if (!q) {
      scored.push({ score: 1, row, meta });
      continue;
    }
    const ticker = row.ticker.toLowerCase();
    const name = row.company_name.toLowerCase();
    const industry = (meta?.industry ?? "").toLowerCase();
    let score = 0;
    if (ticker === q) score = 100;
    else if (ticker.startsWith(q)) score = 80;
    else if (name.includes(q)) score = 60;
    else if (ticker.includes(q)) score = 40;
    else if (q.length >= 4 && industry.includes(q)) score = 20;
    if (score > 0) {
      scored.push({ score, row, meta });
    }
  }
  scored.sort((a, b) => b.score - a.score || a.row.ticker.localeCompare(b.row.ticker));
  return scored.map(({ row, meta }) => ({ row, meta }));
}

function openApiSpec(): Record<string, unknown> {
  return {
    openapi: "3.1.0",
    info: {
      title: "mizan — Auditable Shariah Equity Screening API",
      version: "0.1.1",
      description:
        "Public-data-only Shariah stock compliance screening from SEC EDGAR filings. Returns one verdict per standard (AAOIFI SS 21/59 and DJIM Feb 2026) with exact ratios, filing provenance, and dividend purification %. Informational only — not a fatwa or investment advice.",
    },
    servers: [{ url: "https://mizan.mazen.au" }],
    paths: {
      "/api/search": {
        get: {
          operationId: "searchCompanies",
          summary: "Search companies by name or ticker and compare standards",
          parameters: [
            { name: "q", in: "query", required: true, schema: { type: "string" }, description: "Company name or ticker, e.g. Tesla, Alphabet, NVDA, SpaceX" },
            { name: "lease_policy", in: "query", required: false, schema: { type: "string", enum: ["inclusive", "exclusive"], default: "inclusive" } },
          ],
          responses: { "200": { description: "Matching DivergenceRow entries with SEC filing provenance" } },
        },
      },
      "/api/company/{ticker}": {
        get: {
          operationId: "getCompany",
          summary: "Get detailed compliance math, ratios, and purification % for a ticker",
          parameters: [
            { name: "ticker", in: "path", required: true, schema: { type: "string" } },
            { name: "lease_policy", in: "query", required: false, schema: { type: "string", enum: ["inclusive", "exclusive"], default: "inclusive" } },
          ],
          responses: {
            "200": { description: "Detailed company screening verdict and filing facts" },
            "404": { description: "Ticker not found in current public snapshot bundle" },
          },
        },
      },
      "/api/matrix": {
        get: {
          operationId: "listMatrix",
          summary: "Return the full public SEC EDGAR Divergence Matrix",
          parameters: [
            { name: "lease_policy", in: "query", required: false, schema: { type: "string", enum: ["inclusive", "exclusive"], default: "inclusive" } },
          ],
          responses: { "200": { description: "Full Divergence Matrix bundle" } },
        },
      },
    },
  };
}

function mcpToolsList(): Record<string, unknown> {
  return {
    tools: [
      {
        name: "mizan_search_company",
        description: "Search public US companies by name or ticker (e.g. 'Tesla', 'Alphabet', 'Nvidia', 'SpaceX', 'Anthropic') and return side-by-side AAOIFI SS 21/59 and DJIM Feb 2026 verdicts. Not a fatwa.",
        inputSchema: {
          type: "object",
          properties: {
            query: { type: "string", description: "Company name or ticker symbol." },
            lease_policy: { type: "string", enum: ["inclusive", "exclusive"], description: "Include or exclude IFRS-16/operating lease liabilities in AAOIFI debt ratio." },
          },
          required: ["query"],
          additionalProperties: false,
        },
      },
      {
        name: "mizan_compare_standards",
        description: "Compare AAOIFI SS 21/59 vs DJIM Feb 2026 verdicts for a single ticker, preserving disagreements instead of merging.",
        inputSchema: {
          type: "object",
          properties: {
            ticker: { type: "string", description: "Ticker symbol (e.g. AAPL, NVDA, GOOGL, SPCX)." },
            lease_policy: { type: "string", enum: ["inclusive", "exclusive"] },
          },
          required: ["ticker"],
          additionalProperties: false,
        },
      },
      {
        name: "mizan_explain_company",
        description: "Return full ratio breakdowns, SEC EDGAR source URL, filing period, unverified flags, and dividend purification ratio for a ticker.",
        inputSchema: {
          type: "object",
          properties: {
            ticker: { type: "string", description: "Ticker symbol." },
            lease_policy: { type: "string", enum: ["inclusive", "exclusive"] },
          },
          required: ["ticker"],
          additionalProperties: false,
        },
      },
      {
        name: "mizan_list_divergences",
        description: "List all companies in the current public snapshot bundle where AAOIFI SS 21/59 and DJIM Feb 2026 disagree or return DOUBTFUL.",
        inputSchema: {
          type: "object",
          properties: {
            lease_policy: { type: "string", enum: ["inclusive", "exclusive"] },
          },
          additionalProperties: false,
        },
      },
    ],
  };
}

function asString(val: unknown): string {
  return typeof val === "string" ? val : "";
}

function toolOk(payload: unknown): Record<string, unknown> {
  return {
    content: [{ type: "text", text: JSON.stringify(payload, null, 2) }],
    isError: false,
  };
}

function toolErr(message: string): Record<string, unknown> {
  return {
    content: [{ type: "text", text: JSON.stringify({ error: message }) }],
    isError: true,
  };
}

function handleMcpToolCall(bundle: MatrixBundle, params: Record<string, unknown>): Record<string, unknown> {
  const name = asString(params.name);
  const rawArgs = params.arguments;
  const args: Record<string, unknown> =
    rawArgs && typeof rawArgs === "object" && !Array.isArray(rawArgs)
      ? (rawArgs as Record<string, unknown>)
      : {};
  const policy = parseLeasePolicy(asString(args.lease_policy));

  if (name === "mizan_search_company") {
    const query = asString(args.query);
    if (!query.trim()) return toolErr("Missing required argument 'query'.");
    const matches = searchCompanies(bundle, query, policy).slice(0, 10);
    return toolOk({
      note: "Informational only — not a fatwa or investment advice.",
      bundle_generated_at: bundle.generated_at,
      bundle_sha256: bundle.sha256,
      count: matches.length,
      results: matches,
    });
  }

  if (name === "mizan_compare_standards" || name === "mizan_explain_company") {
    const ticker = asString(args.ticker).trim().toUpperCase();
    if (!ticker) return toolErr("Missing required argument 'ticker'.");
    const row = rowsForPolicy(bundle, policy).find((r) => r.ticker.toUpperCase() === ticker);
    if (!row) return toolErr(`Ticker '${ticker}' is not in the current ${bundle.company_count}-company public snapshot bundle.`);
    const meta = bundle.companies[row.ticker] ?? null;
    return toolOk({
      note: "Informational only — not a fatwa or investment advice.",
      bundle_generated_at: bundle.generated_at,
      bundle_sha256: bundle.sha256,
      row,
      ...(name === "mizan_explain_company" ? { company_filing: meta } : {}),
    });
  }

  if (name === "mizan_list_divergences") {
    const rows = rowsForPolicy(bundle, policy).filter((r) => {
      if (!r.standards_agree) return true;
      return Object.values(r.standards).some((s) => s.verdict === "doubtful");
    });
    return toolOk({
      note: "Informational only — not a fatwa or investment advice.",
      lease_policy: policy,
      bundle_generated_at: bundle.generated_at,
      count: rows.length,
      divergences: rows,
    });
  }

  return toolErr(`Unknown tool '${name}'.`);
}

async function handleMcpPost(request: Request, ctx: ExecutionContext): Promise<Response> {
  let body: JsonRpcRequest;
  try {
    body = (await request.json()) as JsonRpcRequest;
  } catch {
    return jsonResp({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Invalid JSON" } }, 400);
  }
  if (body.id === undefined) {
    return new Response(null, { status: 202, headers: CORS_HEADERS });
  }
  const method = body.method ?? "";
  if (method === "initialize") {
    return jsonResp({
      jsonrpc: "2.0",
      id: body.id,
      result: {
        protocolVersion: MCP_PROTOCOL_VERSION,
        capabilities: { tools: {} },
        serverInfo: { name: "mizan-edge", version: "0.1.1" },
      },
    });
  }
  if (method === "ping") {
    return jsonResp({ jsonrpc: "2.0", id: body.id, result: {} });
  }
  if (method === "tools/list") {
    return jsonResp({ jsonrpc: "2.0", id: body.id, result: mcpToolsList() });
  }
  if (method === "tools/call") {
    const bundle = await fetchBundle(ctx);
    return jsonResp({
      jsonrpc: "2.0",
      id: body.id,
      result: handleMcpToolCall(bundle, body.params ?? {}),
    });
  }
  return jsonResp({
    jsonrpc: "2.0",
    id: body.id,
    error: { code: -32601, message: `Method not found: ${method}` },
  });
}

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    if (path === "/openapi.json") {
      return jsonResp(openApiSpec());
    }

    try {
      if (path === "/mcp") {
        if (request.method === "POST") {
          return await handleMcpPost(request, ctx);
        }
        if (request.method === "GET") {
          const bundle = await fetchBundle(ctx);
          return jsonResp({
            name: "mizan-edge",
            transport: "streamable-http",
            protocolVersion: MCP_PROTOCOL_VERSION,
            endpoint: "https://mizan.mazen.au/mcp",
            tools: ["mizan_search_company", "mizan_compare_standards", "mizan_explain_company", "mizan_list_divergences"],
            company_count: bundle.company_count,
            generated_at: bundle.generated_at,
          });
        }
        return jsonResp({ error: "Method not allowed" }, 405);
      }

      if (path === "/api/matrix") {
        const bundle = await fetchBundle(ctx);
        const policy = parseLeasePolicy(url.searchParams.get("lease_policy"));
        return jsonResp({
          schema_version: bundle.schema_version,
          generated_at: bundle.generated_at,
          sha256: bundle.sha256,
          company_count: bundle.company_count,
          lease_policy: policy,
          rows: rowsForPolicy(bundle, policy),
          companies: bundle.companies,
        });
      }

      if (path === "/api/search") {
        const bundle = await fetchBundle(ctx);
        const q = url.searchParams.get("q") ?? "";
        const policy = parseLeasePolicy(url.searchParams.get("lease_policy"));
        return jsonResp({
          generated_at: bundle.generated_at,
          sha256: bundle.sha256,
          lease_policy: policy,
          results: searchCompanies(bundle, q, policy),
        });
      }

      if (path.startsWith("/api/company/")) {
        const bundle = await fetchBundle(ctx);
        const ticker = decodeURIComponent(path.slice("/api/company/".length)).trim().toUpperCase();
        const policy = parseLeasePolicy(url.searchParams.get("lease_policy"));
        const row = rowsForPolicy(bundle, policy).find((r) => r.ticker.toUpperCase() === ticker);
        if (!row) {
          return jsonResp({ error: `Ticker '${ticker}' not found in public snapshot bundle.` }, 404);
        }
        return jsonResp({
          generated_at: bundle.generated_at,
          sha256: bundle.sha256,
          row,
          company: bundle.companies[row.ticker] ?? null,
        });
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : "Internal error";
      return jsonResp({ error: message }, 502);
    }

    if (env.ASSETS) {
      return env.ASSETS.fetch(request);
    }
    return serveStaticAsset(path, ctx);
  },
};
