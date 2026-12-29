from datetime import date
from decimal import Decimal
from typing import Annotated

from pydantic import (
    AfterValidator,
    BaseModel,
    ConfigDict,
    Field,
    PlainSerializer,
    field_validator,
)


def _validate_finite_decimal(value: Decimal) -> Decimal:
    if not value.is_finite():
        raise ValueError("Decimal value must be finite")
    return Decimal("0") if value == 0 else value


def _serialize_decimal(value: Decimal) -> str:
    normalized = Decimal("0") if value == 0 else value
    return format(normalized, "f")


StrDecimal = Annotated[
    Decimal,
    AfterValidator(_validate_finite_decimal),
    PlainSerializer(_serialize_decimal, return_type=str, when_used="json"),
]


def _empty_decimal_dict() -> dict[str, StrDecimal]:
    return {}


def _empty_str_list() -> list[str]:
    return []


def _empty_str_dict() -> dict[str, str]:
    return {}


class FilingSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid")

    ticker: str = Field(min_length=1)
    company_name: str = Field(min_length=1)
    exchange: str = Field(min_length=1)
    currency: str = Field(min_length=1)
    fiscal_period: str = Field(min_length=1)
    filing_date: date
    source: str = Field(min_length=1)
    source_url: str | None = None
    industry: str = ""
    gics_group: str | None = None
    business_summary: str = ""
    facts: dict[str, StrDecimal] = Field(default_factory=_empty_decimal_dict)
    unverified_flags: list[str] = Field(default_factory=_empty_str_list)
    provenance_notes: dict[str, str] = Field(default_factory=_empty_str_dict)
    interest_excluded_from_activity_revenue: bool = True


class ByodMarketCap(BaseModel):
    model_config = ConfigDict(extra="forbid")

    ticker: str = Field(min_length=1)
    cik: int = Field(gt=0)
    market_cap: StrDecimal = Field(gt=Decimal("0"))
    currency: str = "USD"
    exchange: str = "NASDAQ"
    as_of_date: date
    market_cap_24m_avg: StrDecimal | None = Field(default=None, gt=Decimal("0"))
    trailing_36m_avg_market_cap: StrDecimal | None = Field(default=None, gt=Decimal("0"))
    company_name: str | None = None
    industry: str = ""
    gics_group: str | None = None
    business_summary: str = ""
    non_interest_cash: StrDecimal | None = Field(default=None, ge=Decimal("0"))
    non_permissible_activity_revenue: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    provenance_note: str = "caller-supplied BYOD market cap"

    @field_validator("cik", mode="before")
    @classmethod
    def _parse_cik(cls, value: int | str) -> int:
        if isinstance(value, str):
            stripped = value.strip().upper().removeprefix("CIK")
            return int(stripped, 10)
        return value


class FootnoteAdjustment(BaseModel):
    model_config = ConfigDict(extra="forbid")

    fact_key: str = Field(min_length=1)
    amount: StrDecimal
    page_number: int | None = None
    note_ref: str = ""
    description: str = ""


def _empty_adjustments() -> list[FootnoteAdjustment]:
    return []


class AsxPdfExtraction(BaseModel):
    model_config = ConfigDict(extra="forbid")

    ticker: str = Field(min_length=1)
    company_name: str = Field(min_length=1)
    exchange: str = "ASX"
    currency: str = "AUD"
    fiscal_period: str = Field(min_length=1)
    filing_date: date
    source: str = "ASX Annual Report PDF"
    source_url: str | None = None
    industry: str = ""
    gics_group: str | None = None
    business_summary: str = ""
    market_cap: StrDecimal = Field(gt=Decimal("0"))
    market_cap_24m_avg: StrDecimal | None = Field(default=None, gt=Decimal("0"))
    total_assets: StrDecimal
    total_liabilities: StrDecimal
    total_equity: StrDecimal
    short_term_debt: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    long_term_debt: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    ifrs16_lease_liabilities: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    total_interest_bearing_debt: StrDecimal = Field(ge=Decimal("0"))
    cash_and_sti: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    accounts_receivable: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    total_revenue: StrDecimal = Field(ge=Decimal("0"))
    interest_income: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    interest_income_operating: StrDecimal | None = Field(default=None, ge=Decimal("0"))
    interest_income_non_operating: StrDecimal | None = Field(default=None, ge=Decimal("0"))
    non_permissible_activity_revenue: StrDecimal = Field(default=Decimal("0"), ge=Decimal("0"))
    diluted_shares: StrDecimal | None = Field(default=None, gt=Decimal("0"))
    non_interest_cash: StrDecimal | None = Field(default=None, ge=Decimal("0"))
    interest_excluded_from_activity_revenue: bool = True
    footnote_adjustments: list[FootnoteAdjustment] = Field(default_factory=_empty_adjustments)
    provenance_notes: dict[str, str] = Field(default_factory=_empty_str_dict)


class BalanceSheetAuditResult(BaseModel):
    model_config = ConfigDict(extra="forbid")

    passed: bool
    accounting_identity_ok: bool
    accounting_identity_diff_ratio: StrDecimal
    ifrs16_lease_check_ok: bool
    footnote_locators_ok: bool
    interest_invariant_ok: bool
    errors: list[str] = Field(default_factory=_empty_str_list)
    warnings: list[str] = Field(default_factory=_empty_str_list)


class LotPurificationInput(BaseModel):
    model_config = ConfigDict(extra="forbid")

    lot_id: str = Field(min_length=1)
    ticker: str = Field(min_length=1)
    fiscal_year: str = Field(min_length=1)
    acquired_date: date
    shares_held_on_ex_div: StrDecimal = Field(gt=Decimal("0"))
    holding_days_in_fy: int = Field(ge=0)
    days_in_fy: int = Field(gt=0)
    dividend_received_base: StrDecimal = Field(ge=Decimal("0"))
    filing_to_base_fx: StrDecimal = Field(default=Decimal("1"), gt=Decimal("0"))
