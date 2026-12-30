const el = (id) => document.getElementById(id);

const state = {
  leasePolicy: "inclusive",
  query: "",
  divergencesOnly: false,
  data: null,
  selectedTicker: null,
};

function verdictLabel(v) {
  if (v === "compliant") return "Compliant";
  if (v === "non_compliant") return "Non-compliant";
  return "Needs check";
}

function verdictDotClass(v) {
  if (v === "compliant") return "v-ok";
  if (v === "non_compliant") return "v-err";
  return "v-warn";
}

function fmtPct(raw) {
  if (raw === null || raw === undefined || raw === "") return "—";
  const n = Number(raw);
  if (!Number.isFinite(n)) return String(raw);
  return `${(n * 100).toFixed(2)}%`;
}

function makeVerdictTag(v) {
  const span = document.createElement("span");
  span.className = "verdict-tag";
  const dot = document.createElement("span");
  dot.className = `verdict-dot ${verdictDotClass(v)}`;
  dot.setAttribute("aria-hidden", "true");
  span.append(dot, verdictLabel(v));
  return span;
}

function keyRatioText(std) {
  if (!std || !Array.isArray(std.ratio_results)) return "";
  const debt = std.ratio_results.find((r) => r.rule_id.includes("debt") || r.rule_id.includes("leverage"));
  if (!debt || debt.observed_value === null) return "";
  return `Debt ${fmtPct(debt.observed_value)}`;
}

async function fetchMatrix() {
  try {
    el("error-banner").hidden = true;
    const res = await fetch(`/api/matrix?lease_policy=${encodeURIComponent(state.leasePolicy)}`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    state.data = await res.json();
    const dateShort = (state.data.generated_at || "").slice(0, 10);
    el("bundle-meta").textContent = `${state.data.company_count} filings · ${dateShort}`;
    render();
    if (state.selectedTicker) showDetail(state.selectedTicker);
  } catch (err) {
    el("error-text").textContent = `Could not load filing snapshot (${err}). Refresh the page to retry.`;
    el("error-banner").hidden = false;
  }
}

function filteredRows() {
  if (!state.data) return [];
  const q = state.query.trim().toLowerCase();
  const rows = state.data.rows.filter((row) => {
    if (state.divergencesOnly) {
      const anyDoubt = Object.values(row.standards).some((s) => s.verdict === "doubtful");
      if (row.standards_agree && !anyDoubt) return false;
    }
    if (!q) return true;
    const meta = state.data.companies[row.ticker];
    return (
      row.ticker.toLowerCase().includes(q) ||
      row.company_name.toLowerCase().includes(q) ||
      (q.length >= 4 && (meta?.industry || "").toLowerCase().includes(q))
    );
  });
  return rows;
}

function render() {
  const rows = filteredRows();
  const total = state.data?.company_count || 0;
  const leaseLabel = state.leasePolicy === "inclusive" ? "IFRS-16 leases included" : "IFRS-16 leases excluded";
  el("result-summary").textContent =
    `Showing ${rows.length} of ${total} companies · ${leaseLabel} · Click any row for exact ratios and SEC filing links`;

  const tbody = el("matrix-tbody");
  tbody.replaceChildren();

  if (rows.length === 0) {
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = 6;
    td.textContent = "No matching company in the current public snapshot bundle. Try Tesla, Alphabet, Nvidia, SpaceX, or Apple.";
    tr.appendChild(td);
    tbody.appendChild(tr);
    return;
  }

  for (const row of rows) {
    const tr = document.createElement("tr");
    tr.addEventListener("click", () => showDetail(row.ticker));

    const th = document.createElement("th");
    th.scope = "row";
    th.textContent = row.ticker;
    const sub = document.createElement("span");
    sub.className = "company-sub";
    sub.textContent = row.company_name;
    th.appendChild(sub);
    tr.appendChild(th);

    const tdPeriod = document.createElement("td");
    tdPeriod.dataset.label = "Period";
    tdPeriod.textContent = row.fiscal_period;
    tr.appendChild(tdPeriod);

    const aaoifi = row.standards.AAOIFI_SS21_59;
    const tdA = document.createElement("td");
    tdA.dataset.label = "AAOIFI SS 21/59";
    if (aaoifi) {
      tdA.appendChild(makeVerdictTag(aaoifi.verdict));
      const rSpan = document.createElement("span");
      rSpan.className = "ratio-inline";
      rSpan.textContent = keyRatioText(aaoifi);
      tdA.appendChild(rSpan);
    } else {
      tdA.textContent = "—";
    }
    tr.appendChild(tdA);

    const djim = row.standards.DJIM_SPDJI_2026_02;
    const tdD = document.createElement("td");
    tdD.dataset.label = "DJIM Feb 2026";
    if (djim) {
      tdD.appendChild(makeVerdictTag(djim.verdict));
      const rSpan = document.createElement("span");
      rSpan.className = "ratio-inline";
      rSpan.textContent = keyRatioText(djim);
      tdD.appendChild(rSpan);
    } else {
      tdD.textContent = "—";
    }
    tr.appendChild(tdD);

    const tdP = document.createElement("td");
    tdP.dataset.label = "Purification %";
    tdP.className = "num";
    tdP.textContent = aaoifi?.purification_ratio ? fmtPct(aaoifi.purification_ratio) : "—";
    tr.appendChild(tdP);

    const tdN = document.createElement("td");
    tdN.dataset.label = "Notes";
    tdN.className = "notes-cell";
    const flags = state.data.companies[row.ticker]?.unverified_flags || [];
    if (flags.length > 0) {
      tdN.textContent = flags.join(", ").replaceAll("_", " ");
    } else {
      tdN.textContent = row.standards_agree ? "Standards agree" : row.divergence_summary;
    }
    tr.appendChild(tdN);

    tbody.appendChild(tr);
  }
}

function showDetail(ticker) {
  if (!state.data) return;
  const row = state.data.rows.find((r) => r.ticker === ticker);
  if (!row) return;
  state.selectedTicker = ticker;
  const meta = state.data.companies[ticker];

  el("detail-title").textContent = `${row.company_name} (${row.ticker})`;
  const bits = [row.exchange, row.fiscal_period];
  if (meta?.filing_date) bits.push(`Filed ${meta.filing_date}`);
  if (meta?.industry) bits.push(meta.industry);
  el("detail-meta").textContent = bits.join(" · ");

  const grid = el("detail-standards");
  grid.replaceChildren();
  for (const std of Object.values(row.standards)) {
    const col = document.createElement("div");
    col.className = "std-col";

    const head = document.createElement("div");
    head.className = "std-head";
    const title = document.createElement("span");
    title.className = "std-name";
    title.textContent = std.standard_name;
    head.append(title, makeVerdictTag(std.verdict));
    col.appendChild(head);

    const list = document.createElement("ul");
    list.className = "ratio-list";
    for (const rr of std.ratio_results) {
      const li = document.createElement("li");
      li.className = "ratio-item";
      const top = document.createElement("div");
      top.className = "ratio-top";
      const lbl = document.createElement("span");
      lbl.textContent = rr.name;
      const val = document.createElement("span");
      val.className = "mono";
      val.textContent = `${fmtPct(rr.observed_value)} / < ${fmtPct(rr.threshold)}`;
      top.append(lbl, val);

      const sub = document.createElement("div");
      sub.className = "ratio-sub";
      sub.textContent = `${verdictLabel(rr.verdict)} · ${rr.reason}${rr.provenance_locator ? ` (${rr.provenance_locator})` : ""}`;
      li.append(top, sub);
      list.appendChild(li);
    }
    col.appendChild(list);

    if (std.doubtful_reasons?.length > 0) {
      const d = document.createElement("p");
      d.className = "ratio-sub";
      d.textContent = `Check needed: ${std.doubtful_reasons.join(" · ")}`;
      col.appendChild(d);
    }
    if (std.purification_ratio) {
      const p = document.createElement("p");
      p.className = "ratio-sub";
      p.textContent = `Dividend purification ratio: ${fmtPct(std.purification_ratio)} (not a tax-deductible donation).`;
      col.appendChild(p);
    }
    grid.appendChild(col);
  }

  const foot = el("detail-foot");
  foot.replaceChildren();
  if (meta?.source_url) {
    const link = document.createElement("a");
    link.href = meta.source_url;
    link.target = "_blank";
    link.rel = "noopener";
    link.textContent = `Source: ${meta.source}`;
    foot.appendChild(link);
  }
  if (meta?.facts?.cash_and_sti) {
    const sep = document.createTextNode(` · Cash + STI: $${(Number(meta.facts.cash_and_sti) / 1e9).toFixed(2)}B`);
    foot.appendChild(sep);
  }
  if (meta?.facts?.total_interest_bearing_debt) {
    const sep = document.createTextNode(` · Total debt (incl. leases): $${(Number(meta.facts.total_interest_bearing_debt) / 1e9).toFixed(2)}B`);
    foot.appendChild(sep);
  }

  el("detail-panel").hidden = false;
  el("detail-panel").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

el("search-input").addEventListener("input", (e) => {
  state.query = e.target.value;
  render();
});

el("btn-lease-incl").addEventListener("click", () => {
  if (state.leasePolicy === "inclusive") return;
  state.leasePolicy = "inclusive";
  el("btn-lease-incl").setAttribute("aria-pressed", "true");
  el("btn-lease-excl").setAttribute("aria-pressed", "false");
  fetchMatrix();
});

el("btn-lease-excl").addEventListener("click", () => {
  if (state.leasePolicy === "exclusive") return;
  state.leasePolicy = "exclusive";
  el("btn-lease-incl").setAttribute("aria-pressed", "false");
  el("btn-lease-excl").setAttribute("aria-pressed", "true");
  fetchMatrix();
});

for (const chip of document.querySelectorAll(".chip")) {
  chip.addEventListener("click", () => {
    if (chip.dataset.div === "true") {
      state.divergencesOnly = !state.divergencesOnly;
      chip.classList.toggle("active", state.divergencesOnly);
      render();
      return;
    }
    state.divergencesOnly = false;
    el("btn-filter-div").classList.remove("active");
    const q = chip.dataset.q || "";
    state.query = q;
    el("search-input").value = q;
    render();
    if (q) showDetail(q);
  });
}

el("btn-close-detail").addEventListener("click", () => {
  state.selectedTicker = null;
  el("detail-panel").hidden = true;
});

for (const btn of document.querySelectorAll("[data-copy]")) {
  btn.addEventListener("click", async () => {
    const text = el(btn.dataset.copy).textContent;
    try {
      await navigator.clipboard.writeText(text);
      const orig = btn.textContent;
      btn.textContent = "Copied";
      setTimeout(() => { btn.textContent = orig; }, 1800);
    } catch {
      btn.textContent = "Select & copy";
    }
  });
}

fetchMatrix();
