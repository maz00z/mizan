from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import httpx
from pydantic import TypeAdapter

from mizan_adapters.edgar_xbrl import (
    SEC_COMPANYFACTS_URL_TEMPLATE,
    EdgarFetchError,
    build_prospectus_placeholder_snapshot,
    fetch_company_facts,
    load_byod_file,
    normalize_company_facts,
    write_snapshots_file,
)
from mizan_adapters.models import FilingSnapshot


def _build_snapshots(byod_path: Path, snapshots_out: Path, delay_s: float) -> list[FilingSnapshot]:
    entries = load_byod_file(byod_path)
    snapshots: list[FilingSnapshot] = []
    with httpx.Client(follow_redirects=True) as client:
        for idx, entry in enumerate(entries):
            if idx > 0 and delay_s > 0:
                time.sleep(delay_s)
            url = SEC_COMPANYFACTS_URL_TEMPLATE.format(cik=entry.cik)
            try:
                facts = fetch_company_facts(entry.cik, client=client)
                if not facts.facts.get("us-gaap"):
                    snapshots.append(
                        build_prospectus_placeholder_snapshot(
                            entry,
                            note="SEC EDGAR CompanyFacts returned 0 us-gaap tags; recent IPO prospectus requires manual audit.",
                        )
                    )
                else:
                    snapshots.append(normalize_company_facts(facts, entry, source_url=url))
                print(f"[ok] {entry.ticker} ({entry.cik:010d}) -> {snapshots[-1].fiscal_period}")
            except EdgarFetchError as exc:
                print(f"[placeholder] {entry.ticker}: {exc}")
                snapshots.append(build_prospectus_placeholder_snapshot(entry, note=str(exc)))
    write_snapshots_file(snapshots, snapshots_out)
    return snapshots


def _run_mizan_matrix(
    repo_root: Path,
    snapshots_path: Path,
    lease_policy: str,
) -> list[dict[str, Any]]:
    cmd = [
        "cargo",
        "run",
        "--quiet",
        "--manifest-path",
        str(repo_root / "Cargo.toml"),
        "--",
        "matrix",
        "--snapshots",
        str(snapshots_path),
        "--rules-dir",
        str(repo_root / "rules"),
        "--overlays-dir",
        str(repo_root / "overlays"),
        "--lease-policy",
        lease_policy,
        "--json",
    ]
    res = subprocess.run(cmd, capture_output=True, text=True, check=True, timeout=180)
    adapter: TypeAdapter[list[dict[str, Any]]] = TypeAdapter(list[dict[str, Any]])
    return adapter.validate_json(res.stdout)


def _build_bundle(
    repo_root: Path,
    snapshots_path: Path,
    snapshots: list[FilingSnapshot],
    bundle_out: Path,
) -> None:
    inclusive = _run_mizan_matrix(repo_root, snapshots_path, "inclusive")
    exclusive = _run_mizan_matrix(repo_root, snapshots_path, "exclusive")
    meta_by_ticker = {
        s.ticker: {
            "source": s.source,
            "source_url": s.source_url,
            "filing_date": s.filing_date.isoformat(),
            "fiscal_period": s.fiscal_period,
            "industry": s.industry,
            "currency": s.currency,
            "unverified_flags": s.unverified_flags,
            "facts": {k: str(v) for k, v in s.facts.items()},
            "provenance_notes": s.provenance_notes,
        }
        for s in snapshots
    }
    payload_core = {
        "schema_version": "1.0.0",
        "generated_at": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "company_count": len(snapshots),
        "companies": meta_by_ticker,
        "matrix": {
            "inclusive": inclusive,
            "exclusive": exclusive,
        },
    }
    canonical = json.dumps(payload_core, sort_keys=True, separators=(",", ":")).encode("utf-8")
    digest = hashlib.sha256(canonical).hexdigest()
    bundle = {
        **payload_core,
        "sha256": digest,
    }
    bundle_out.parent.mkdir(parents=True, exist_ok=True)
    bundle_out.write_text(json.dumps(bundle, indent=2) + "\n", encoding="utf-8")
    print(f"[bundle] wrote {len(snapshots)} companies -> {bundle_out} (sha256={digest[:16]}...)")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Build Top-US SEC EDGAR snapshot bundle and signed mizan Divergence Matrix"
    )
    parser.add_argument("--byod", type=Path, required=True)
    parser.add_argument("--snapshots-out", type=Path, required=True)
    parser.add_argument("--bundle-out", type=Path, required=True)
    parser.add_argument("--repo-root", type=Path, default=Path(".."))
    parser.add_argument("--delay", type=float, default=0.25)
    args = parser.parse_args(argv)

    snaps = _build_snapshots(args.byod, args.snapshots_out, args.delay)
    _build_bundle(args.repo_root.resolve(), args.snapshots_out.resolve(), snaps, args.bundle_out.resolve())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
