from __future__ import annotations

import argparse
import json
import time
from datetime import date
from decimal import Decimal
from pathlib import Path
from typing import Annotated

import httpx
from pydantic import BaseModel, BeforeValidator, ConfigDict, Field, TypeAdapter

from mizan_adapters.models import ByodMarketCap, FilingSnapshot, StrDecimal

# SEC Akamai WAF requires `AppName ContactEmail` without URLs or parentheses.
SEC_USER_AGENT = "mizan-oss research@mizan-oss.org"
SEC_COMPANYFACTS_URL_TEMPLATE = "https://data.sec.gov/api/xbrl/companyfacts/CIK{cik:010d}.json"
ANNUAL_FORMS: frozenset[str] = frozenset({"10-K", "10-K/A", "20-F", "20-F/A"})
INTERIM_FORMS: frozenset[str] = frozenset({"10-Q", "10-Q/A", "S-1", "S-1/A"})
TREASURY_CASH_DOUBT_RATIO = Decimal("0.05")
MIN_ANNUAL_DURATION_DAYS = 300
MAX_ANNUAL_DURATION_DAYS = 385
MIN_INTERIM_DURATION_DAYS = 60
MAX_INTERIM_DURATION_DAYS = 305


def _coerce_sec_decimal(value: Decimal | int | float | str) -> Decimal:
    if isinstance(value, float):
        return Decimal(str(value))
    if isinstance(value, Decimal):
        return value
    return Decimal(value)


SecDecimal = Annotated[Decimal, BeforeValidator(_coerce_sec_decimal)]


class EdgarFetchError(RuntimeError):
    pass


class SecFactEntry(BaseModel):
    model_config = ConfigDict(extra="ignore")

    start: date | None = None
    end: date
    val: SecDecimal
    accn: str | None = ""
    fy: int | None = None
    fp: str | None = None
    form: str | None = ""
    filed: date | None = None
    frame: str | None = None


class SecConceptData(BaseModel):
    model_config = ConfigDict(extra="ignore")

    label: str | None = None
    description: str | None = None
    units: dict[str, list[SecFactEntry]] = Field(default_factory=dict)


class SecCompanyFacts(BaseModel):
    model_config = ConfigDict(extra="ignore")

    cik: int
    entityName: str | None = ""
    facts: dict[str, dict[str, SecConceptData]] = Field(default_factory=dict)


class SelectedFact(BaseModel):
    model_config = ConfigDict(extra="forbid")

    tag: str
    value: Decimal
    entry: SecFactEntry


def _find_filing_anchor(company_facts: SecCompanyFacts, unit: str) -> tuple[SecFactEntry, bool]:
    us_gaap = company_facts.facts.get("us-gaap", {})
    anchor_tags = (
        "Assets",
        "RevenueFromContractWithCustomerExcludingAssessedTax",
        "Revenues",
        "StockholdersEquity",
    )
    annual_candidates: list[SecFactEntry] = []
    for tag in anchor_tags:
        concept = us_gaap.get(tag)
        if concept is None:
            continue
        for entry in concept.units.get(unit, []):
            if entry.form in ANNUAL_FORMS and entry.fp == "FY":
                if entry.start is not None:
                    days = (entry.end - entry.start).days
                    if not (MIN_ANNUAL_DURATION_DAYS <= days <= MAX_ANNUAL_DURATION_DAYS):
                        continue
                annual_candidates.append(entry)
    if annual_candidates:
        return max(annual_candidates, key=lambda e: (e.end, e.filed or date.min, e.accn or "")), False

    interim_candidates: list[SecFactEntry] = []
    for tag in anchor_tags:
        concept = us_gaap.get(tag)
        if concept is None:
            continue
        for entry in concept.units.get(unit, []):
            if entry.form in INTERIM_FORMS:
                interim_candidates.append(entry)
    if not interim_candidates:
        raise EdgarFetchError(
            f"No annual 10-K/20-F or interim 10-Q/S-1 XBRL anchor facts found for CIK {company_facts.cik:010d}"
        )
    return max(interim_candidates, key=lambda e: (e.end, e.filed or date.min, e.accn or "")), True


def _select_instant_fact(
    company_facts: SecCompanyFacts,
    tag_candidates: tuple[tuple[str, str], ...],
    unit: str,
    target_end: date,
    target_accn: str,
    allowed_forms: frozenset[str] = ANNUAL_FORMS,
) -> SelectedFact | None:
    for tolerance_days in (0, 7):
        for taxonomy, tag in tag_candidates:
            concept = company_facts.facts.get(taxonomy, {}).get(tag)
            if concept is None:
                continue
            matches = [
                entry
                for entry in concept.units.get(unit, [])
                if entry.start is None
                and entry.form in allowed_forms
                and abs((entry.end - target_end).days) <= tolerance_days
            ]
            if matches:
                best = max(
                    matches,
                    key=lambda e: (
                        e.accn == target_accn,
                        e.end == target_end,
                        e.filed or date.min,
                        e.end,
                    ),
                )
                return SelectedFact(tag=f"{taxonomy}:{tag}", value=best.val, entry=best)
    return None


def _select_duration_fact(
    company_facts: SecCompanyFacts,
    tag_candidates: tuple[tuple[str, str], ...],
    unit: str,
    target_end: date,
    target_accn: str,
    allowed_forms: frozenset[str] = ANNUAL_FORMS,
    min_days: int = MIN_ANNUAL_DURATION_DAYS,
    max_days: int = MAX_ANNUAL_DURATION_DAYS,
) -> SelectedFact | None:
    for tolerance_days in (0, 7):
        for taxonomy, tag in tag_candidates:
            concept = company_facts.facts.get(taxonomy, {}).get(tag)
            if concept is None:
                continue
            matches: list[SecFactEntry] = []
            for entry in concept.units.get(unit, []):
                if entry.start is None or entry.form not in allowed_forms:
                    continue
                days = (entry.end - entry.start).days
                if not (min_days <= days <= max_days):
                    continue
                if abs((entry.end - target_end).days) <= tolerance_days:
                    matches.append(entry)
            if matches:
                best = max(
                    matches,
                    key=lambda e: (
                        e.accn == target_accn,
                        e.end == target_end,
                        e.filed or date.min,
                        e.end,
                    ),
                )
                return SelectedFact(tag=f"{taxonomy}:{tag}", value=best.val, entry=best)
    return None


def build_prospectus_placeholder_snapshot(
    byod: ByodMarketCap,
    source_url: str | None = None,
    note: str = "No structured us-gaap XBRL facts published on SEC EDGAR CompanyFacts yet (e.g. recent IPO prospectus only).",
) -> FilingSnapshot:
    resolved_url = source_url or f"https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={byod.cik:010d}&type=&dateb=&owner=include&count=40"
    return FilingSnapshot(
        ticker=byod.ticker,
        company_name=byod.company_name or byod.ticker,
        exchange=byod.exchange,
        currency=byod.currency,
        fiscal_period="IPO / Prospectus Pending XBRL",
        filing_date=byod.as_of_date,
        source="SEC EDGAR (No XBRL CompanyFacts Yet)",
        source_url=resolved_url,
        industry=byod.industry,
        gics_group=byod.gics_group,
        business_summary=byod.business_summary,
        facts={
            "market_cap": byod.market_cap,
            "market_cap_24m_avg": byod.market_cap_24m_avg or byod.market_cap,
            "non_interest_cash": byod.non_interest_cash or Decimal("0"),
            "non_permissible_activity_revenue": byod.non_permissible_activity_revenue,
        },
        unverified_flags=["prospectus_no_xbrl_facts", "treasury_cash_footnote"],
        provenance_notes={
            "market_cap": f"{byod.provenance_note} (as_of={byod.as_of_date.isoformat()})",
            "xbrl_status": note,
        },
        interest_excluded_from_activity_revenue=True,
    )


def normalize_company_facts(
    company_facts: SecCompanyFacts,
    byod: ByodMarketCap,
    source_url: str | None = None,
) -> FilingSnapshot:
    unit = byod.currency
    anchor, is_interim = _find_filing_anchor(company_facts, unit)
    allowed_forms = INTERIM_FORMS if is_interim else ANNUAL_FORMS
    min_dur = MIN_INTERIM_DURATION_DAYS if is_interim else MIN_ANNUAL_DURATION_DAYS
    max_dur = MAX_INTERIM_DURATION_DAYS if is_interim else MAX_ANNUAL_DURATION_DAYS
    target_end = anchor.end
    target_accn = anchor.accn or ""
    target_fy = anchor.fy if anchor.fy is not None else target_end.year
    filing_date = anchor.filed if anchor.filed is not None else target_end
    fiscal_period = (
        f"{anchor.fp or 'Interim'}-{target_end.year} ({anchor.form or '10-Q'})"
        if is_interim
        else f"FY{target_fy}"
    )

    provenance_notes: dict[str, str] = {
        "market_cap": f"{byod.provenance_note} (as_of={byod.as_of_date.isoformat()})",
        "sec_accession": target_accn,
        "period_end": target_end.isoformat(),
    }
    unverified_flags: list[str] = []
    if is_interim:
        unverified_flags.append("interim_or_ipo_filing")
        provenance_notes["interim_filing_source"] = f"{anchor.form} ending {target_end.isoformat()}"

    def require_instant(
        fact_name: str,
        tags: tuple[tuple[str, str], ...],
    ) -> Decimal:
        selected = _select_instant_fact(
            company_facts, tags, unit, target_end, target_accn, allowed_forms
        )
        if selected is None:
            raise EdgarFetchError(
                f"{byod.ticker}: missing required XBRL fact {fact_name} across {tags}"
            )
        provenance_notes[fact_name] = selected.tag
        return selected.value

    def optional_instant(
        fact_name: str,
        tags: tuple[tuple[str, str], ...],
        fact_unit: str = unit,
        forms: frozenset[str] | None = None,
    ) -> Decimal | None:
        selected = _select_instant_fact(
            company_facts, tags, fact_unit, target_end, target_accn, forms or allowed_forms
        )
        if selected is None:
            return None
        provenance_notes[fact_name] = selected.tag
        return selected.value

    def optional_duration(
        fact_name: str,
        tags: tuple[tuple[str, str], ...],
        fact_unit: str = unit,
    ) -> Decimal | None:
        selected = _select_duration_fact(
            company_facts,
            tags,
            fact_unit,
            target_end,
            target_accn,
            allowed_forms,
            min_dur,
            max_dur,
        )
        if selected is None:
            return None
        provenance_notes[fact_name] = selected.tag
        return selected.value

    total_assets = require_instant("total_assets", (("us-gaap", "Assets"),))
    total_equity = optional_instant(
        "total_equity",
        (
            ("us-gaap", "StockholdersEquity"),
            ("us-gaap", "StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest"),
        ),
    )
    total_liabilities = optional_instant("total_liabilities", (("us-gaap", "Liabilities"),))
    if total_liabilities is None and total_equity is not None:
        total_liabilities = total_assets - total_equity
        provenance_notes["total_liabilities"] = "derived: total_assets - total_equity"
    if total_equity is None and total_liabilities is not None:
        total_equity = total_assets - total_liabilities
        provenance_notes["total_equity"] = "derived: total_assets - total_liabilities"
    if total_liabilities is None or total_equity is None:
        raise EdgarFetchError(f"{byod.ticker}: missing total_liabilities or total_equity")

    cash_equiv = optional_instant(
        "cash_and_cash_equivalents",
        (
            ("us-gaap", "CashAndCashEquivalentsAtCarryingValue"),
            ("us-gaap", "CashCashEquivalentsRestrictedCashAndRestrictedCashEquivalents"),
        ),
    )
    sti = optional_instant(
        "short_term_investments",
        (
            ("us-gaap", "ShortTermInvestments"),
            ("us-gaap", "MarketableSecuritiesCurrent"),
            ("us-gaap", "AvailableForSaleSecuritiesDebtSecuritiesCurrent"),
            ("us-gaap", "AvailableForSaleSecuritiesDebtSecurities"),
            ("us-gaap", "AvailableForSaleSecuritiesCurrent"),
            ("us-gaap", "MarketableSecurities"),
        ),
    )
    if sti is None:
        sti = optional_instant(
            "short_term_investments",
            (
                ("us-gaap", "MarketableSecuritiesCurrent"),
                ("us-gaap", "AvailableForSaleSecuritiesDebtSecurities"),
                ("us-gaap", "ShortTermInvestments"),
            ),
            forms=ANNUAL_FORMS | INTERIM_FORMS,
        )
    if cash_equiv is not None and sti is not None:
        cash_and_sti = cash_equiv + sti
        provenance_notes["cash_and_sti"] = (
            f"{provenance_notes['cash_and_cash_equivalents']} + {provenance_notes['short_term_investments']}"
        )
    else:
        combined_cash = optional_instant(
            "cash_and_sti",
            (
                ("us-gaap", "CashCashEquivalentsAndShortTermInvestments"),
                ("us-gaap", "CashAndShortTermInvestments"),
            ),
        )
        if combined_cash is not None:
            cash_and_sti = combined_cash
            if cash_equiv is None:
                cash_equiv = combined_cash
            if sti is None:
                sti = max(Decimal("0"), combined_cash - cash_equiv)
        else:
            cash_equiv = cash_equiv if cash_equiv is not None else Decimal("0")
            sti = sti if sti is not None else Decimal("0")
            cash_and_sti = cash_equiv + sti
            provenance_notes["cash_and_sti"] = "cash_and_cash_equivalents + short_term_investments"

    accounts_receivable = optional_instant(
        "accounts_receivable",
        (
            ("us-gaap", "AccountsReceivableNetCurrent"),
            ("us-gaap", "AccountsReceivableNet"),
            ("us-gaap", "ReceivablesNetCurrent"),
        ),
    )
    if accounts_receivable is None:
        accounts_receivable = Decimal("0")
        provenance_notes["accounts_receivable"] = "not reported; defaulted to 0"

    debt_current = optional_instant("short_term_debt", (("us-gaap", "DebtCurrent"),))
    if debt_current is not None:
        short_term_debt = debt_current
    else:
        st_borrowings = optional_instant(
            "short_term_borrowings",
            (
                ("us-gaap", "ShortTermBorrowings"),
                ("us-gaap", "CommercialPaper"),
            ),
        )
        lt_debt_current = optional_instant(
            "long_term_debt_current",
            (
                ("us-gaap", "LongTermDebtCurrent"),
                ("us-gaap", "LongTermDebtAndCapitalLeaseObligationsCurrent"),
            ),
        )
        short_term_debt = (st_borrowings or Decimal("0")) + (lt_debt_current or Decimal("0"))
        parts = [
            provenance_notes[k]
            for k in ("short_term_borrowings", "long_term_debt_current")
            if k in provenance_notes
        ]
        provenance_notes["short_term_debt"] = " + ".join(parts) if parts else "none reported (0)"

    long_term_debt = optional_instant(
        "long_term_debt",
        (
            ("us-gaap", "LongTermDebtNoncurrent"),
            ("us-gaap", "LongTermDebt"),
            ("us-gaap", "LongTermDebtAndCapitalLeaseObligations"),
        ),
    )
    if long_term_debt is None:
        long_term_debt = Decimal("0")
        provenance_notes["long_term_debt"] = "none reported (0)"

    op_lease_total = optional_instant(
        "lease_liabilities",
        (("us-gaap", "OperatingLeaseLiability"),),
    )
    if op_lease_total is not None:
        lease_liabilities = op_lease_total
    else:
        op_lease_cur = optional_instant(
            "operating_lease_liability_current",
            (("us-gaap", "OperatingLeaseLiabilityCurrent"),),
        )
        op_lease_noncur = optional_instant(
            "operating_lease_liability_noncurrent",
            (("us-gaap", "OperatingLeaseLiabilityNoncurrent"),),
        )
        lease_liabilities = (op_lease_cur or Decimal("0")) + (op_lease_noncur or Decimal("0"))
        lease_parts = [
            provenance_notes[k]
            for k in ("operating_lease_liability_current", "operating_lease_liability_noncurrent")
            if k in provenance_notes
        ]
        provenance_notes["lease_liabilities"] = (
            " + ".join(lease_parts) if lease_parts else "none reported (0)"
        )

    interest_bearing_debt_ex_leases = short_term_debt + long_term_debt
    total_interest_bearing_debt = interest_bearing_debt_ex_leases + lease_liabilities
    provenance_notes["interest_bearing_debt_ex_leases"] = "short_term_debt + long_term_debt"
    provenance_notes["total_interest_bearing_debt"] = (
        "short_term_debt + long_term_debt + lease_liabilities"
    )

    total_revenue = optional_duration(
        "total_revenue",
        (
            ("us-gaap", "RevenueFromContractWithCustomerExcludingAssessedTax"),
            ("us-gaap", "Revenues"),
            ("us-gaap", "SalesRevenueNet"),
            ("us-gaap", "RevenueFromContractWithCustomerIncludingAssessedTax"),
        ),
    )
    if total_revenue is None:
        raise EdgarFetchError(f"{byod.ticker}: missing annual total_revenue")

    interest_income_operating = optional_duration(
        "interest_income_operating",
        (
            ("us-gaap", "InterestAndDividendIncomeOperating"),
            ("us-gaap", "InterestIncomeOperating"),
        ),
    )
    interest_income_non_operating = optional_duration(
        "interest_income_non_operating",
        (
            ("us-gaap", "InvestmentIncomeInterest"),
            ("us-gaap", "InterestIncomeOther"),
            ("us-gaap", "InvestmentIncomeInterestAndDividend"),
        ),
    )
    if interest_income_operating is None and interest_income_non_operating is None:
        interest_income_operating = Decimal("0")
        interest_income_non_operating = Decimal("0")
        interest_income = Decimal("0")
        provenance_notes["interest_income"] = "not separately disclosed in standard XBRL tags (0)"
        unverified_flags.append("interest_income_not_disclosed")
    else:
        interest_income_operating = interest_income_operating or Decimal("0")
        interest_income_non_operating = interest_income_non_operating or Decimal("0")
        interest_income = interest_income_operating + interest_income_non_operating
        provenance_notes["interest_income"] = (
            "interest_income_operating + interest_income_non_operating"
        )

    diluted_shares = optional_duration(
        "diluted_shares",
        (
            ("us-gaap", "WeightedAverageNumberOfDilutedSharesOutstanding"),
            ("us-gaap", "WeightedAverageNumberOfSharesOutstandingBasic"),
        ),
        fact_unit="shares",
    )
    if diluted_shares is None:
        diluted_shares = optional_instant(
            "diluted_shares",
            (("dei", "EntityCommonStockSharesOutstanding"),),
            fact_unit="shares",
        )

    if (
        byod.market_cap > Decimal("0")
        and (cash_and_sti / byod.market_cap) >= TREASURY_CASH_DOUBT_RATIO
        and byod.non_interest_cash is None
    ):
        unverified_flags.append("treasury_cash_footnote")

    market_cap_24m_avg = byod.market_cap_24m_avg or byod.market_cap
    if byod.market_cap_24m_avg is None:
        provenance_notes["market_cap_24m_avg"] = "fallback to caller-supplied BYOD spot market_cap"
    else:
        provenance_notes["market_cap_24m_avg"] = (
            f"{byod.provenance_note} 24m avg (as_of={byod.as_of_date.isoformat()})"
        )

    non_interest_cash = (
        byod.non_interest_cash if byod.non_interest_cash is not None else Decimal("0")
    )
    if byod.non_interest_cash is not None:
        provenance_notes["non_interest_cash"] = "audited footnote breakdown supplied via BYOD"
    else:
        provenance_notes["non_interest_cash"] = "unverified (defaulted to 0 conservative floor)"

    facts: dict[str, StrDecimal] = {
        "market_cap": byod.market_cap,
        "market_cap_24m_avg": market_cap_24m_avg,
        "total_assets": total_assets,
        "total_liabilities": total_liabilities,
        "total_equity": total_equity,
        "cash_and_cash_equivalents": cash_equiv,
        "short_term_investments": sti,
        "cash_and_sti": cash_and_sti,
        "non_interest_cash": non_interest_cash,
        "accounts_receivable": accounts_receivable,
        "short_term_debt": short_term_debt,
        "long_term_debt": long_term_debt,
        "lease_liabilities": lease_liabilities,
        "ifrs16_lease_liabilities": lease_liabilities,
        "interest_bearing_debt_ex_leases": interest_bearing_debt_ex_leases,
        "total_interest_bearing_debt": total_interest_bearing_debt,
        "total_revenue": total_revenue,
        "interest_income": interest_income,
        "interest_income_operating": interest_income_operating,
        "interest_income_non_operating": interest_income_non_operating,
        "non_permissible_activity_revenue": byod.non_permissible_activity_revenue,
    }
    if diluted_shares is not None:
        facts["diluted_shares"] = diluted_shares
    if byod.trailing_36m_avg_market_cap is not None:
        facts["trailing_36m_avg_market_cap"] = byod.trailing_36m_avg_market_cap

    resolved_url = source_url or SEC_COMPANYFACTS_URL_TEMPLATE.format(cik=byod.cik)
    company_name = byod.company_name or company_facts.entityName or byod.ticker

    return FilingSnapshot(
        ticker=byod.ticker,
        company_name=company_name,
        exchange=byod.exchange,
        currency=byod.currency,
        fiscal_period=fiscal_period,
        filing_date=filing_date,
        source=f"SEC EDGAR CompanyFacts XBRL ({anchor.form})",
        source_url=resolved_url,
        industry=byod.industry,
        gics_group=byod.gics_group,
        business_summary=byod.business_summary,
        facts=facts,
        unverified_flags=unverified_flags,
        provenance_notes=provenance_notes,
        interest_excluded_from_activity_revenue=True,
    )


def fetch_company_facts(
    cik: int,
    client: httpx.Client | None = None,
    timeout_s: float = 30.0,
) -> SecCompanyFacts:
    url = SEC_COMPANYFACTS_URL_TEMPLATE.format(cik=cik)
    headers = {
        "User-Agent": SEC_USER_AGENT,
        "Accept": "application/json",
    }
    if client is not None:
        response = client.get(url, headers=headers, timeout=timeout_s)
    else:
        with httpx.Client(follow_redirects=True) as managed_client:
            response = managed_client.get(url, headers=headers, timeout=timeout_s)
    if response.status_code != 200:
        raise EdgarFetchError(
            f"SEC EDGAR request failed for CIK {cik:010d}: HTTP {response.status_code}"
        )
    return SecCompanyFacts.model_validate_json(response.content)


def build_snapshots_from_byod(
    byod_entries: list[ByodMarketCap],
    request_delay_s: float = 0.2,
) -> list[FilingSnapshot]:
    snapshots: list[FilingSnapshot] = []
    with httpx.Client(follow_redirects=True) as client:
        for index, entry in enumerate(byod_entries):
            if index > 0 and request_delay_s > 0:
                time.sleep(request_delay_s)
            url = SEC_COMPANYFACTS_URL_TEMPLATE.format(cik=entry.cik)
            facts = fetch_company_facts(entry.cik, client=client)
            snapshots.append(normalize_company_facts(facts, entry, source_url=url))
    return snapshots


def load_byod_file(path: Path) -> list[ByodMarketCap]:
    adapter = TypeAdapter(list[ByodMarketCap])
    return adapter.validate_json(path.read_bytes())


def write_snapshots_file(snapshots: list[FilingSnapshot], out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    payload = [snapshot.model_dump(mode="json") for snapshot in snapshots]
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Fetch SEC EDGAR CompanyFacts XBRL and emit mizan FilingSnapshot JSON"
    )
    parser.add_argument(
        "--byod",
        type=Path,
        required=True,
        help="Path to caller-supplied BYOD market caps JSON file",
    )
    parser.add_argument(
        "--out",
        type=Path,
        required=True,
        help="Output path for generated FilingSnapshot JSON array",
    )
    parser.add_argument(
        "--delay",
        type=float,
        default=0.2,
        help="Polite inter-request delay in seconds for SEC EDGAR rate limiting",
    )
    args = parser.parse_args(argv)
    byod_path: Path = args.byod
    out_path: Path = args.out
    delay: float = args.delay

    entries = load_byod_file(byod_path)
    snapshots = build_snapshots_from_byod(entries, request_delay_s=delay)
    write_snapshots_file(snapshots, out_path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
