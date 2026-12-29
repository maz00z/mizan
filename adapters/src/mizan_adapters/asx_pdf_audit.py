from __future__ import annotations

from decimal import Decimal

from mizan_adapters.models import (
    AsxPdfExtraction,
    BalanceSheetAuditResult,
    FilingSnapshot,
    StrDecimal,
)

ACCOUNTING_IDENTITY_TOLERANCE = Decimal("0.005")
TREASURY_CASH_DOUBT_RATIO = Decimal("0.05")


class AsxAuditError(ValueError):
    def __init__(self, audit_result: BalanceSheetAuditResult) -> None:
        self.audit_result = audit_result
        super().__init__("; ".join(audit_result.errors))


def audit_asx_extraction(extraction: AsxPdfExtraction) -> BalanceSheetAuditResult:
    errors: list[str] = []
    warnings: list[str] = []

    if extraction.total_assets <= Decimal("0"):
        accounting_identity_ok = False
        diff_ratio = Decimal("1")
        errors.append("total_assets must be strictly positive")
    else:
        diff = abs(
            extraction.total_assets - (extraction.total_liabilities + extraction.total_equity)
        )
        diff_ratio = diff / extraction.total_assets
        accounting_identity_ok = diff_ratio <= ACCOUNTING_IDENTITY_TOLERANCE
        if not accounting_identity_ok:
            errors.append(
                f"accounting identity mismatch: diff_ratio={diff_ratio:.6f} > {ACCOUNTING_IDENTITY_TOLERANCE}"
            )

    ifrs16_lease_check_ok = (
        extraction.ifrs16_lease_liabilities <= extraction.total_interest_bearing_debt
    )
    if not ifrs16_lease_check_ok:
        errors.append(
            "IFRS-16 lease liabilities exceed total_interest_bearing_debt "
            f"({extraction.ifrs16_lease_liabilities} > {extraction.total_interest_bearing_debt})"
        )

    footnote_locators_ok = True
    adjusted_keys: set[str] = set()
    for idx, adjustment in enumerate(extraction.footnote_adjustments):
        if adjustment.page_number is None or adjustment.page_number < 1:
            footnote_locators_ok = False
            errors.append(
                f"footnote adjustment[{idx}] ({adjustment.fact_key}) is missing a valid page_number >= 1"
            )
        if not adjustment.note_ref.strip():
            footnote_locators_ok = False
            errors.append(f"footnote adjustment[{idx}] ({adjustment.fact_key}) is missing note_ref")
        adjusted_keys.add(adjustment.fact_key)

    if extraction.non_interest_cash is not None and "non_interest_cash" not in adjusted_keys:
        footnote_locators_ok = False
        errors.append(
            "non_interest_cash supplied without a page-located footnote_adjustments entry"
        )

    interest_invariant_ok = extraction.interest_excluded_from_activity_revenue
    if not interest_invariant_ok:
        errors.append(
            "interest_excluded_from_activity_revenue must be True to prevent double-counting"
        )

    if (
        extraction.cash_and_sti / extraction.market_cap >= TREASURY_CASH_DOUBT_RATIO
        and extraction.non_interest_cash is None
    ):
        warnings.append(
            "cash_and_sti / market_cap >= 0.05 without non_interest_cash footnote breakdown; "
            "treasury_cash_footnote flag will be attached"
        )

    passed = (
        accounting_identity_ok
        and ifrs16_lease_check_ok
        and footnote_locators_ok
        and interest_invariant_ok
    )

    return BalanceSheetAuditResult(
        passed=passed,
        accounting_identity_ok=accounting_identity_ok,
        accounting_identity_diff_ratio=diff_ratio,
        ifrs16_lease_check_ok=ifrs16_lease_check_ok,
        footnote_locators_ok=footnote_locators_ok,
        interest_invariant_ok=interest_invariant_ok,
        errors=errors,
        warnings=warnings,
    )


def convert_asx_to_snapshot(extraction: AsxPdfExtraction) -> FilingSnapshot:
    audit_result = audit_asx_extraction(extraction)
    if not audit_result.passed:
        raise AsxAuditError(audit_result)

    debt_ex_leases = max(
        Decimal("0"),
        extraction.total_interest_bearing_debt - extraction.ifrs16_lease_liabilities,
    )
    market_cap_24m_avg = extraction.market_cap_24m_avg or extraction.market_cap
    non_interest_cash = (
        extraction.non_interest_cash if extraction.non_interest_cash is not None else Decimal("0")
    )
    interest_op = (
        extraction.interest_income_operating
        if extraction.interest_income_operating is not None
        else Decimal("0")
    )
    interest_non_op = (
        extraction.interest_income_non_operating
        if extraction.interest_income_non_operating is not None
        else extraction.interest_income
    )
    total_interest = (
        interest_op + interest_non_op
        if (
            extraction.interest_income_operating is not None
            or extraction.interest_income_non_operating is not None
        )
        else extraction.interest_income
    )

    facts: dict[str, StrDecimal] = {
        "market_cap": extraction.market_cap,
        "market_cap_24m_avg": market_cap_24m_avg,
        "total_assets": extraction.total_assets,
        "total_liabilities": extraction.total_liabilities,
        "total_equity": extraction.total_equity,
        "short_term_debt": extraction.short_term_debt,
        "long_term_debt": extraction.long_term_debt,
        "lease_liabilities": extraction.ifrs16_lease_liabilities,
        "ifrs16_lease_liabilities": extraction.ifrs16_lease_liabilities,
        "interest_bearing_debt_ex_leases": debt_ex_leases,
        "total_interest_bearing_debt": extraction.total_interest_bearing_debt,
        "cash_and_sti": extraction.cash_and_sti,
        "non_interest_cash": non_interest_cash,
        "accounts_receivable": extraction.accounts_receivable,
        "total_revenue": extraction.total_revenue,
        "interest_income": total_interest,
        "interest_income_operating": interest_op,
        "interest_income_non_operating": interest_non_op,
        "non_permissible_activity_revenue": extraction.non_permissible_activity_revenue,
    }
    if extraction.diluted_shares is not None:
        facts["diluted_shares"] = extraction.diluted_shares

    provenance_notes = dict(extraction.provenance_notes)
    for adjustment in extraction.footnote_adjustments:
        facts[adjustment.fact_key] = adjustment.amount
        detail = f"p.{adjustment.page_number} ({adjustment.note_ref})"
        if adjustment.description:
            detail = f"{detail}: {adjustment.description}"
        provenance_notes[f"footnote:{adjustment.fact_key}"] = detail

    unverified_flags: list[str] = []
    if (
        extraction.cash_and_sti / extraction.market_cap >= TREASURY_CASH_DOUBT_RATIO
        and extraction.non_interest_cash is None
    ):
        unverified_flags.append("treasury_cash_footnote")

    return FilingSnapshot(
        ticker=extraction.ticker,
        company_name=extraction.company_name,
        exchange=extraction.exchange,
        currency=extraction.currency,
        fiscal_period=extraction.fiscal_period,
        filing_date=extraction.filing_date,
        source=extraction.source,
        source_url=extraction.source_url,
        industry=extraction.industry,
        gics_group=extraction.gics_group,
        business_summary=extraction.business_summary,
        facts=facts,
        unverified_flags=unverified_flags,
        provenance_notes=provenance_notes,
        interest_excluded_from_activity_revenue=True,
    )
