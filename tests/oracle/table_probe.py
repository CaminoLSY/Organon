"""Describe delimited tables and predict join sizes without performing a join."""
import argparse
import csv
import json
from collections import Counter
from datetime import UTC, datetime
from pathlib import Path


def read_table(path, *, keys=(), missing=(), column_missing=(), time_field=None, delimiter=None, encoding="utf-8-sig"):
    sep = delimiter or ("\t" if path.suffix.lower() in {".tsv", ".tab"} else ",")
    markers = {"", *missing}
    keys_seen = Counter()
    missing_cells = {}
    ranges = {}
    invalid_dates = 0
    absent_keys = 0
    rows = 0
    with path.open(encoding=encoding, newline="") as handle:
        reader = csv.reader(handle, delimiter=sep, strict=True)
        header = next(reader, None)
        if not header or "" in header or len(set(header)) != len(header):
            raise ValueError("Supply a header with distinct, nonempty column names.")
        needed = list(keys) + ([time_field] if time_field else [])
        unknown = set(needed) - set(header)
        if unknown:
            raise ValueError(f"Unknown columns: {sorted(unknown)}")
        if len(set(keys)) != len(keys):
            raise ValueError("The key repeats a column.")
        field_markers = {name: set(markers) for name in header}
        for assignment in column_missing:
            name, sep, value = assignment.partition("=")
            if not sep or name not in field_markers:
                raise ValueError(f"Expected an existing COLUMN=VALUE marker: {assignment}")
            field_markers[name].add(value)
        positions = [header.index(k) for k in keys]
        time_index = header.index(time_field) if time_field else None
        missing_cells = {name: Counter() for name in header}
        for row in reader:
            if not row:
                continue
            if len(row) != len(header):
                raise ValueError(f"Record ending on line {reader.line_num} has {len(row)} fields, expected {len(header)}.")
            rows += 1
            for name, value in zip(header, row, strict=True):
                if value in field_markers[name]:
                    missing_cells[name][value] += 1
            if keys:
                key = tuple(row[i] for i in positions)
                if any(value in field_markers[name] for name, value in zip(keys, key, strict=True)):
                    absent_keys += 1
                else:
                    keys_seen[key] += 1
            if time_index is not None and row[time_index] not in field_markers[time_field]:
                try:
                    stamp = datetime.fromisoformat(row[time_index].replace("Z", "+00:00"))
                    kind = "naive"
                    if stamp.utcoffset() is not None:
                        stamp = stamp.astimezone(UTC)
                        kind = "utc"
                    lo, hi = ranges.get(kind, (stamp, stamp))
                    ranges[kind] = min(lo, stamp), max(hi, stamp)
                except (ValueError, OverflowError):
                    invalid_dates += 1
    info = {"rows": rows, "missing_by_column_and_marker": missing_cells}
    if keys:
        info["key"] = {"columns": list(keys), "incomplete_rows": absent_keys,
                       "distinct_complete_keys": len(keys_seen),
                       "repeated_keys": sum(n > 1 for n in keys_seen.values()),
                       "excess_rows_over_one_per_present_key": sum(n - 1 for n in keys_seen.values())}
    if time_field:
        info["time"] = {"column": time_field, "invalid_nonmissing": invalid_dates,
                        "iso_ranges": {k: [d.isoformat() for d in v] for k, v in ranges.items()}}
    return info, keys_seen


def join_counts(left, a, right, b):
    matched_left = sum(n for key, n in a.items() if key in b)
    matched_right = sum(n for key, n in b.items() if key in a)
    inner = sum(n * b[key] for key, n in a.items())
    lost_left = left["rows"] - matched_left
    return {"policy": "Exact strings; any marked component makes a key unmatchable.",
            "matched_left_rows": matched_left, "unmatched_left_rows": lost_left,
            "unmatched_right_rows": right["rows"] - matched_right,
            "distinct_many_to_many_keys": sum(n > 1 and b[key] > 1 for key, n in a.items()),
            "inner_join_rows": inner, "left_join_rows": inner + lost_left,
            "inner_rows_per_left_row": inner / left["rows"] if left["rows"] else None,
            "extra_matches_over_matched_left_rows": inner - matched_left}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("left", type=Path)
    parser.add_argument("--key", action="append", default=[], help="Repeat for a composite key, in order.")
    parser.add_argument("--right", type=Path)
    parser.add_argument("--right-key", action="append", help="Defaults to the left key columns.")
    parser.add_argument("--missing", action="append", default=[], help="Exact marker for both files. Empty fields always count.")
    parser.add_argument("--column-missing", action="append", default=[], metavar="COLUMN=VALUE", help="Left column-specific marker.")
    parser.add_argument("--right-column-missing", action="append", default=[], metavar="COLUMN=VALUE", help="Right column-specific marker.")
    parser.add_argument("--time", help="Left ISO time column. Offset-aware and naive ranges stay separate.")
    parser.add_argument("--delimiter", choices=("comma", "tab"), help="Default by each filename.")
    parser.add_argument("--encoding", default="utf-8-sig")
    args = parser.parse_args()
    right_key = args.right_key or args.key
    if ((args.right_key or args.right_column_missing) and not args.right) or (args.right and (not args.key or len(right_key) != len(args.key))):
        parser.error("A join needs equal numbers of keys on both sides.")
    settings = {"missing": args.missing, "delimiter": {"tab": "\t", "comma": ","}.get(args.delimiter),
                "encoding": args.encoding}
    try:
        left, a = read_table(args.left, keys=args.key, column_missing=args.column_missing, time_field=args.time, **settings)
        result = {"left": left}
        if args.right:
            right, b = read_table(args.right, keys=right_key, column_missing=args.right_column_missing, **settings)
            result.update(right=right, join=join_counts(left, a, right, b))
    except (OSError, UnicodeError, LookupError, ValueError, csv.Error) as error:
        parser.exit(2, f"Unable to inspect complete input: {error}\n")
    print(json.dumps(result, indent=2, ensure_ascii=True))


if __name__ == "__main__":
    main()
