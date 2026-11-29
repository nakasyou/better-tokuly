#!/usr/bin/env python3
"""Export a local Tokuly news-click snapshot with pseudonymous user keys."""

from __future__ import annotations

import argparse
import csv
import hashlib
import hmac
import os
import subprocess
import sys
from pathlib import Path


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--since-days", type=int, default=180)
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    database_url = os.environ.get("TOKULY_DATABASE_URL")
    salt = os.environ.get("TOKULY_NEWS_EXPORT_SALT")
    if not database_url:
        raise SystemExit("TOKULY_DATABASE_URL is required (source it from tools/dev/infra.sh env)")
    if not salt or len(salt) < 32:
        raise SystemExit("TOKULY_NEWS_EXPORT_SALT must be a private random value of at least 32 characters")
    if args.since_days < 1:
        raise SystemExit("--since-days must be positive")
    if args.output.exists():
        raise SystemExit(f"refusing to overwrite {args.output}")

    query = f"""\
SELECT c.user_id::text, c.article_id::text, c.last_clicked_at, n.title, n.summary
FROM news_clicks c
JOIN news_articles n ON n.id = c.article_id
WHERE c.last_clicked_at >= now() - interval '{args.since_days} days'
ORDER BY c.user_id, c.last_clicked_at, c.article_id
"""
    psql_env = os.environ.copy()
    psql_env["PGDATABASE"] = database_url
    psql_env.pop("TOKULY_DATABASE_URL", None)
    psql_env.pop("TOKULY_NEWS_EXPORT_SALT", None)
    process = subprocess.Popen(
        ["psql", "--no-psqlrc", "--csv", "--set", "ON_ERROR_STOP=1", "--command", query],
        stdout=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        env=psql_env,
    )
    assert process.stdout is not None
    args.output.parent.mkdir(parents=True, exist_ok=True)
    output_created = False
    try:
        output_fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        output_created = True
        with os.fdopen(output_fd, "w", newline="", encoding="utf-8") as destination:
            reader = csv.DictReader(process.stdout)
            writer = csv.DictWriter(destination, fieldnames=["user_id", "item_id", "timestamp", "title", "summary"])
            writer.writeheader()
            rows = 0
            for row in reader:
                pseudonym = hmac.new(salt.encode(), row["user_id"].encode(), hashlib.sha256).hexdigest()
                writer.writerow(
                    {
                        "user_id": pseudonym,
                        "item_id": row["article_id"],
                        "timestamp": row["last_clicked_at"],
                        "title": row["title"],
                        "summary": row["summary"],
                    }
                )
                rows += 1
        status = process.wait()
        if status != 0:
            if output_created:
                args.output.unlink(missing_ok=True)
            raise SystemExit(status)
    except BaseException:
        if process.poll() is None:
            process.kill()
        process.wait()
        if output_created:
            args.output.unlink(missing_ok=True)
        raise

    print(f"Wrote {rows} pseudonymous interactions to {args.output}", file=sys.stderr)


if __name__ == "__main__":
    main()
