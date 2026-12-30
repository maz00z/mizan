from __future__ import annotations

import json
from datetime import date
from decimal import Decimal
from pathlib import Path

import pytest
from pydantic import TypeAdapter

from mizan_adapters.asx_pdf_audit import (
    AsxAuditError,
    audit_asx_extraction,
    convert_asx_to_snapshot,
)
from mizan_adapters.edgar_xbrl import SecCompanyFacts, normalize_company_facts
from mizan_adapters.models import (
    AsxPdfExtraction,
    ByodMarketCap,
    FilingSnapshot,
    FootnoteAdjustment,
    LotPurificationInput,
)

REPO_ROOT = Path(__file__).resolve().parents[2]


def _make_byod(
    *,
    ticker: str = "TECH",
    cik: int = 123456,
    market_cap: str = "1000000000",
    non_interest_cash: str | None = None,
    non_permissible_activity_revenue: str = "0",
) -> ByodMarketCap:
    return ByodMarketCap(
        ticker=ticker,
        cik=cik,
        market_cap=Decimal(market_cap),
        currency="USD",
        exchange="NASDAQ",
        as_of_date=date(2026, 12, 29),
        company_name=f"{ticker} Corp",
        non_interest_cash=Decimal(non_interest_cash) if non_interest_cash is not None else None,
        non_permissible_activity_revenue=Decimal(non_permissible_activity_revenue),
    )


def _instant(val: int, end: str = "2025-09-27", filed: str = "2025-11-01") -> dict[str, object]:
    return {
        "end": end,
        "val": val,
        "accn": "0000123456-25-000001",
        "fy": 2025,
        "fp": "FY",
        "form": "10-K",
        "filed": filed,
    }


def _duration(
    val: int,
    start: str = "2024-09-29",
    end: str = "2025-09-27",
    filed: str = "2025-11-01",
) -> dict[str, object]:
    return {
        "start": start,
        "end": end,
        "val": val,
        "accn": "0000123456-25-000001",
        "fy": 2025,
        "fp": "FY",
        "form": "10-K",
        "filed": filed,
    }


def _wrap_us_gaap(
    us_gaap: dict[str, list[dict[str, object]]], unit: str = "USD"
) -> SecCompanyFacts:
    facts_map: dict[str, dict[str, object]] = {}
    for tag, entries in us_gaap.items():
        tag_unit = "shares" if "Shares" in tag else unit
        facts_map[tag] = {"units": {tag_unit: entries}}
    return SecCompanyFacts.model_validate(
        {
            "cik": 123456,
            "entityName": "Test Filer Inc.",
            "facts": {"us-gaap": facts_map},
        }
    )


def test_edgar_multitag_normalization_variant_a_and_duration_filter() -> None:
    company_facts = _wrap_us_gaap(
        {
            "Assets": [_instant(500_000_000)],
            "Liabilities": [_instant(220_000_000)],
            "StockholdersEquity": [_instant(280_000_000)],
            "CashAndCashEquivalentsAtCarryingValue": [_instant(20_000_000)],
            "ShortTermInvestments": [_instant(10_000_000)],
            "AccountsReceivableNetCurrent": [_instant(40_000_000)],
            "ShortTermBorrowings": [_instant(5_000_000)],
            "LongTermDebtCurrent": [_instant(15_000_000)],
            "LongTermDebtNoncurrent": [_instant(80_000_000)],
            "OperatingLeaseLiabilityCurrent": [_instant(2_000_000)],
            "OperatingLeaseLiabilityNoncurrent": [_instant(8_000_000)],
            "RevenueFromContractWithCustomerExcludingAssessedTax": [
                _duration(99_999_999, start="2025-06-29", end="2025-09-27", filed="2025-11-02"),
                _duration(400_000_000, start="2024-09-29", end="2025-09-27", filed="2025-11-01"),
            ],
            "InvestmentIncomeInterest": [_duration(1_250_000)],
            "WeightedAverageNumberOfDilutedSharesOutstanding": [_duration(10_000_000)],
        }
    )
    snapshot = normalize_company_facts(company_facts, _make_byod())

    assert snapshot.fiscal_period == "FY2025"
    assert snapshot.facts["total_assets"] == Decimal("500000000")
    assert snapshot.facts["cash_and_sti"] == Decimal("30000000")
    assert snapshot.facts["short_term_debt"] == Decimal("20000000")
    assert snapshot.facts["long_term_debt"] == Decimal("80000000")
    assert snapshot.facts["lease_liabilities"] == Decimal("10000000")
    assert snapshot.facts["ifrs16_lease_liabilities"] == Decimal("10000000")
    assert snapshot.facts["interest_bearing_debt_ex_leases"] == Decimal("100000000")
    assert snapshot.facts["total_interest_bearing_debt"] == Decimal("110000000")
    assert snapshot.facts["total_revenue"] == Decimal("400000000")
    assert snapshot.facts["interest_income"] == Decimal("1250000")
    assert snapshot.facts["interest_income_operating"] == Decimal("0")
    assert snapshot.facts["interest_income_non_operating"] == Decimal("1250000")
    assert snapshot.facts["market_cap_24m_avg"] == Decimal("1000000000")
    assert snapshot.facts["non_interest_cash"] == Decimal("0")
    assert snapshot.facts["diluted_shares"] == Decimal("10000000")
    assert snapshot.unverified_flags == []

    dumped = snapshot.model_dump(mode="json")
    assert dumped["facts"]["total_assets"] == "500000000"
    assert dumped["facts"]["interest_income"] == "1250000"


def test_edgar_multitag_normalization_variant_b_alternate_tags() -> None:
    company_facts = _wrap_us_gaap(
        {
            "Assets": [_instant(300_000_000)],
            "StockholdersEquity": [_instant(180_000_000)],
            "CashAndCashEquivalentsAtCarryingValue": [_instant(15_000_000)],
            "MarketableSecuritiesCurrent": [_instant(5_000_000)],
            "DebtCurrent": [_instant(12_000_000)],
            "LongTermDebt": [_instant(48_000_000)],
            "OperatingLeaseLiability": [_instant(6_000_000)],
            "Revenues": [_duration(250_000_000)],
            "InterestIncomeOther": [_duration(900_000)],
            "WeightedAverageNumberOfDilutedSharesOutstanding": [_duration(5_000_000)],
        }
    )
    snapshot = normalize_company_facts(company_facts, _make_byod())

    assert snapshot.facts["total_liabilities"] == Decimal("120000000")
    assert snapshot.facts["cash_and_sti"] == Decimal("20000000")
    assert snapshot.facts["short_term_debt"] == Decimal("12000000")
    assert snapshot.facts["long_term_debt"] == Decimal("48000000")
    assert snapshot.facts["lease_liabilities"] == Decimal("6000000")
    assert snapshot.facts["total_interest_bearing_debt"] == Decimal("66000000")
    assert snapshot.facts["total_revenue"] == Decimal("250000000")
    assert snapshot.facts["interest_income"] == Decimal("900000")


def test_interest_no_double_counting_invariant() -> None:
    company_facts = _wrap_us_gaap(
        {
            "Assets": [_instant(200_000_000)],
            "Liabilities": [_instant(80_000_000)],
            "StockholdersEquity": [_instant(120_000_000)],
            "CashAndCashEquivalentsAtCarryingValue": [_instant(10_000_000)],
            "Revenues": [_duration(100_000_000)],
            "InvestmentIncomeInterest": [_duration(3_500_000)],
        }
    )
    byod = _make_byod(non_permissible_activity_revenue="1200000")
    snapshot = normalize_company_facts(company_facts, byod)

    assert snapshot.interest_excluded_from_activity_revenue is True
    assert snapshot.facts["interest_income"] == Decimal("3500000")
    assert snapshot.facts["non_permissible_activity_revenue"] == Decimal("1200000")


def test_treasury_cash_doubtful_flag_threshold_and_footnote_override() -> None:
    company_facts = _wrap_us_gaap(
        {
            "Assets": [_instant(200_000_000)],
            "Liabilities": [_instant(50_000_000)],
            "StockholdersEquity": [_instant(150_000_000)],
            "CashAndCashEquivalentsAtCarryingValue": [_instant(30_000_000)],
            "ShortTermInvestments": [_instant(20_000_000)],
            "Revenues": [_duration(100_000_000)],
            "InvestmentIncomeInterest": [_duration(2_000_000)],
        }
    )

    flagged = normalize_company_facts(company_facts, _make_byod(market_cap="1000000000"))
    assert "treasury_cash_footnote" in flagged.unverified_flags

    verified = normalize_company_facts(
        company_facts,
        _make_byod(market_cap="1000000000", non_interest_cash="18000000"),
    )
    assert "treasury_cash_footnote" not in verified.unverified_flags
    assert verified.facts["non_interest_cash"] == Decimal("18000000")


def _valid_asx_extraction(
    *,
    total_assets: str = "1000000000",
    total_liabilities: str = "400000000",
    total_equity: str = "600000000",
    ifrs16_lease_liabilities: str = "45000000",
    total_interest_bearing_debt: str = "180000000",
    cash_and_sti: str = "30000000",
    non_interest_cash: str | None = None,
    interest_excluded_from_activity_revenue: bool = True,
    footnote_adjustments: list[FootnoteAdjustment] | None = None,
) -> AsxPdfExtraction:
    return AsxPdfExtraction(
        ticker="BHP.AX",
        company_name="BHP Group Limited",
        fiscal_period="FY2025",
        filing_date=date(2025, 8, 19),
        market_cap=Decimal("220000000000"),
        total_assets=Decimal(total_assets),
        total_liabilities=Decimal(total_liabilities),
        total_equity=Decimal(total_equity),
        short_term_debt=Decimal("25000000"),
        long_term_debt=Decimal("110000000"),
        ifrs16_lease_liabilities=Decimal(ifrs16_lease_liabilities),
        total_interest_bearing_debt=Decimal(total_interest_bearing_debt),
        cash_and_sti=Decimal(cash_and_sti),
        accounts_receivable=Decimal("50000000"),
        total_revenue=Decimal("550000000"),
        interest_income=Decimal("4000000"),
        non_permissible_activity_revenue=Decimal("0"),
        diluted_shares=Decimal("5070000000"),
        non_interest_cash=Decimal(non_interest_cash) if non_interest_cash is not None else None,
        interest_excluded_from_activity_revenue=interest_excluded_from_activity_revenue,
        footnote_adjustments=footnote_adjustments
        if footnote_adjustments is not None
        else [
            FootnoteAdjustment(
                fact_key="lease_liabilities",
                amount=Decimal(ifrs16_lease_liabilities),
                page_number=114,
                note_ref="Note 19",
                description="IFRS 16 right-of-use lease liabilities",
            )
        ],
    )


def test_asx_pdf_audit_passes_and_emits_valid_snapshot() -> None:
    extraction = _valid_asx_extraction(
        total_assets="1000000000",
        total_liabilities="400000000",
        total_equity="598000000",
    )
    audit = audit_asx_extraction(extraction)
    assert audit.passed is True
    assert audit.accounting_identity_ok is True
    assert audit.accounting_identity_diff_ratio == Decimal("0.002")
    assert audit.ifrs16_lease_check_ok is True
    assert audit.footnote_locators_ok is True
    assert audit.interest_invariant_ok is True

    snapshot = convert_asx_to_snapshot(extraction)
    assert isinstance(snapshot, FilingSnapshot)
    assert snapshot.facts["lease_liabilities"] == Decimal("45000000")
    assert snapshot.facts["interest_bearing_debt_ex_leases"] == Decimal("135000000")
    assert "footnote:lease_liabilities" in snapshot.provenance_notes
    assert "p.114 (Note 19)" in snapshot.provenance_notes["footnote:lease_liabilities"]


def test_asx_pdf_audit_rejects_balance_sheet_mismatch() -> None:
    extraction = _valid_asx_extraction(
        total_assets="1000000000",
        total_liabilities="400000000",
        total_equity="580000000",
    )
    audit = audit_asx_extraction(extraction)
    assert audit.passed is False
    assert audit.accounting_identity_ok is False
    with pytest.raises(AsxAuditError):
        convert_asx_to_snapshot(extraction)


def test_asx_pdf_audit_rejects_ifrs16_exceeding_total_debt() -> None:
    extraction = _valid_asx_extraction(
        ifrs16_lease_liabilities="200000000",
        total_interest_bearing_debt="180000000",
    )
    audit = audit_asx_extraction(extraction)
    assert audit.passed is False
    assert audit.ifrs16_lease_check_ok is False


def test_asx_pdf_audit_requires_page_locators_and_interest_invariant() -> None:
    missing_page = _valid_asx_extraction(
        footnote_adjustments=[
            FootnoteAdjustment(
                fact_key="lease_liabilities",
                amount=Decimal("45000000"),
                page_number=None,
                note_ref="Note 19",
            )
        ]
    )
    audit_missing_page = audit_asx_extraction(missing_page)
    assert audit_missing_page.passed is False
    assert audit_missing_page.footnote_locators_ok is False

    missing_non_interest_note = _valid_asx_extraction(non_interest_cash="10000000")
    audit_missing_nic = audit_asx_extraction(missing_non_interest_note)
    assert audit_missing_nic.passed is False
    assert audit_missing_nic.footnote_locators_ok is False

    bad_interest = _valid_asx_extraction(interest_excluded_from_activity_revenue=False)
    audit_bad_interest = audit_asx_extraction(bad_interest)
    assert audit_bad_interest.passed is False
    assert audit_bad_interest.interest_invariant_ok is False


def test_example_fixtures_validate_against_models() -> None:
    byod_path = REPO_ROOT / "examples" / "byod_market_caps.json"
    lots_path = REPO_ROOT / "examples" / "purify_lots_demo.json"
    snapshots_path = REPO_ROOT / "examples" / "edgar_5_snapshots.json"

    byod_adapter = TypeAdapter(list[ByodMarketCap])
    byod_entries = byod_adapter.validate_json(byod_path.read_bytes())
    assert [entry.ticker for entry in byod_entries] == ["AAPL", "GOOGL", "MSFT", "JNJ", "TSLA"]

    lots_adapter = TypeAdapter(list[LotPurificationInput])
    lots = lots_adapter.validate_json(lots_path.read_bytes())
    assert len(lots) == 4
    lots_raw: list[dict[str, object]] = json.loads(lots_path.read_text(encoding="utf-8"))
    for raw in lots_raw:
        assert isinstance(raw["shares_held_on_ex_div"], str)
        assert isinstance(raw["dividend_received_base"], str)
        assert isinstance(raw["filing_to_base_fx"], str)

    snapshots_adapter = TypeAdapter(list[FilingSnapshot])
    snapshots = snapshots_adapter.validate_json(snapshots_path.read_bytes())
    assert [snap.ticker for snap in snapshots] == ["AAPL", "GOOGL", "MSFT", "JNJ", "TSLA"]
    snapshots_raw_adapter = TypeAdapter(list[dict[str, object]])
    snapshots_raw = snapshots_raw_adapter.validate_json(snapshots_path.read_bytes())
    facts_adapter = TypeAdapter(dict[str, object])
    for snap_raw in snapshots_raw:
        facts = facts_adapter.validate_python(snap_raw["facts"])
        for val in facts.values():
            assert isinstance(val, str)


def test_nvda_captures_available_for_sale_debt_securities_tag() -> None:
    from mizan_adapters.edgar_xbrl import SecCompanyFacts, normalize_company_facts

    payload = {
        "cik": 1045810,
        "entityName": "NVIDIA CORP",
        "facts": {
            "us-gaap": {
                "Assets": {"units": {"USD": [{"end": "2026-01-25", "val": 110000000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
                "StockholdersEquity": {"units": {"USD": [{"end": "2026-01-25", "val": 79000000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
                "CashAndCashEquivalentsAtCarryingValue": {"units": {"USD": [{"end": "2026-01-25", "val": 10605000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
                "AvailableForSaleSecuritiesDebtSecurities": {"units": {"USD": [{"end": "2026-01-25", "val": 36200000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
                "RevenueFromContractWithCustomerExcludingAssessedTax": {"units": {"USD": [{"start": "2025-01-27", "end": "2026-01-25", "val": 215938000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
                "InvestmentIncomeInterest": {"units": {"USD": [{"start": "2025-01-27", "end": "2026-01-25", "val": 2300000000, "accn": "0001-26-0001", "fy": 2026, "fp": "FY", "form": "10-K", "filed": "2026-02-25"}]}},
            }
        },
    }
    facts = SecCompanyFacts.model_validate(payload)
    byod = ByodMarketCap(
        ticker="NVDA",
        cik=1045810,
        market_cap=Decimal("3400000000000"),
        as_of_date=date(2026, 12, 29),
    )
    snap = normalize_company_facts(facts, byod)
    assert snap.facts["short_term_investments"] == Decimal("36200000000")
    assert snap.facts["cash_and_sti"] == Decimal("46805000000")


def test_interim_10q_fallback_and_prospectus_placeholder() -> None:
    from mizan_adapters.edgar_xbrl import (
        SecCompanyFacts,
        build_prospectus_placeholder_snapshot,
        normalize_company_facts,
    )

    spcx_payload = {
        "cik": 1181412,
        "entityName": "SpaceX",
        "facts": {
            "us-gaap": {
                "Assets": {"units": {"USD": [{"end": "2026-09-30", "val": 254045000000, "accn": "0002-26-0001", "fy": 2026, "fp": "Q3", "form": "10-Q", "filed": "2026-10-29"}]}},
                "StockholdersEquity": {"units": {"USD": [{"end": "2026-09-30", "val": 160000000000, "accn": "0002-26-0001", "fy": 2026, "fp": "Q3", "form": "10-Q", "filed": "2026-10-29"}]}},
                "CashAndCashEquivalentsAtCarryingValue": {"units": {"USD": [{"end": "2026-09-30", "val": 51294000000, "accn": "0002-26-0001", "fy": 2026, "fp": "Q3", "form": "10-Q", "filed": "2026-10-29"}]}},
                "LongTermDebt": {"units": {"USD": [{"end": "2026-09-30", "val": 37861000000, "accn": "0002-26-0001", "fy": 2026, "fp": "Q3", "form": "10-Q", "filed": "2026-10-29"}]}},
                "RevenueFromContractWithCustomerExcludingAssessedTax": {"units": {"USD": [{"start": "2026-01-01", "end": "2026-09-30", "val": 27083000000, "accn": "0002-26-0001", "fy": 2026, "fp": "Q3", "form": "10-Q", "filed": "2026-10-29"}]}},
            }
        },
    }
    spcx_byod = ByodMarketCap(
        ticker="SPCX",
        cik=1181412,
        market_cap=Decimal("2000000000000"),
        as_of_date=date(2026, 12, 29),
    )
    spcx_snap = normalize_company_facts(SecCompanyFacts.model_validate(spcx_payload), spcx_byod)
    assert spcx_snap.fiscal_period == "Q3-2026 (10-Q)"
    assert "interim_or_ipo_filing" in spcx_snap.unverified_flags

    ant_byod = ByodMarketCap(
        ticker="ANT",
        cik=2130357,
        market_cap=Decimal("2120000000000"),
        as_of_date=date(2026, 12, 29),
    )
    ant_snap = build_prospectus_placeholder_snapshot(ant_byod)
    assert "prospectus_no_xbrl_facts" in ant_snap.unverified_flags
