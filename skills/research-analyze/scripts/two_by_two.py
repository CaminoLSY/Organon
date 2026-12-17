"""Exact descriptive calculations for two binary events or two crossed factors."""
import argparse
import csv
import json
from fractions import Fraction
from pathlib import Path


def event_counts(total, a, b, *, either=None, discordant=None):
    """Counts concern the same units, with one binary status per event and unit."""
    if total < 0 or any(x < 0 or x > total for x in (a, b, either, discordant) if x is not None):
        raise ValueError("Each observed count must be between zero and the common population size.")
    low, high = max(0, a + b - total), min(a, b)
    observed_both = set()
    if either is not None:
        observed_both.add(a + b - either)
    if discordant is not None:
        twice = a + b - discordant
        if twice % 2:
            raise ValueError("Marginals and discordant count imply a noninteger overlap.")
        observed_both.add(twice // 2)
    if observed_both:
        if len(observed_both) != 1:
            raise ValueError("The two joint readings disagree.")
        overlap = observed_both.pop()
        if not low <= overlap <= high:
            raise ValueError("The joint reading is incompatible with the marginals.")
        low = high = overlap
    tables = []
    for overlap in sorted({low, high}):
        tables.append({"both": overlap, "a_only": a-overlap, "b_only": b-overlap,
                       "neither": total-a-b+overlap})
    return {"both_range": [low, high], "attaining_tables": tables}


def difference(end, start):
    return None if start is None or end is None else end - start


def crossed_effects(first, second):
    """Values share one outcome scale and ordered arms (baseline, changed)."""
    base_first, changed_first = first
    base_second, changed_second = second
    if all(x is None for x in (*first, *second)):
        raise ValueError("Supply at least one observed cell.")
    at_first = difference(changed_first, base_first)
    at_second = difference(changed_second, base_second)
    return {
        "changed_minus_baseline_at_fixed_level": {"first": at_first, "second": at_second},
        "second_minus_first_within_arm": {
            "baseline": difference(base_second, base_first),
            "changed": difference(changed_second, changed_first),
        },
        "changed_second_minus_baseline_first": difference(changed_second, base_first),
        "additive_interaction": difference(at_second, at_first),
    }


def effects_from_table(path, level_column, levels, method_column, methods, outcome_column, filters):
    """Read one measured outcome per named cell, retaining its source record."""
    roles = (level_column, method_column, outcome_column)
    if len(set(roles)) != 3 or len(set(levels)) != 2 or len(set(methods)) != 2:
        raise ValueError("Give distinct columns, distinct levels and distinct methods.")
    if len(dict(filters)) != len(filters):
        raise ValueError("Each filter column may be specified once.")
    if any(key in roles for key, _ in filters):
        raise ValueError("Filter additional columns, such as cohort or split.")
    positions = {}
    cells = {}
    delimiter = "\t" if path.suffix.lower() in {".tsv", ".tab"} else ","
    with path.open(encoding="utf-8-sig", newline="") as handle:
        rows = csv.reader(handle, delimiter=delimiter, strict=True)
        header = next(rows, None)
        if not header or "" in header or len(set(header)) != len(header):
            raise ValueError("Supply distinct, nonempty column names.")
        for column in (*roles, *dict(filters)):
            if column not in header:
                raise ValueError(f"No column named {column!r}.")
            positions[column] = header.index(column)
        for row in rows:
            if not row:
                continue
            line = rows.line_num
            if len(row) != len(header):
                raise ValueError(f"Wrong number of fields in record ending on line {line}.")
            if any(row[positions[k]] != v for k, v in filters):
                continue
            level, method, raw = (row[positions[c]] for c in roles)
            if level not in levels or method not in methods:
                continue
            key = (level, method)
            if key in cells:
                previous = cells[key]["line_end"]
                raise ValueError(f"Multiple records for {key!r} end on lines {previous} and {line}. "
                                 "Narrow the selection or compute the intended aggregate first.")
            try:
                observation = value(raw.strip() or "?")
            except argparse.ArgumentTypeError as exc:
                raise ValueError(f"Invalid outcome in {outcome_column!r} on line {line}: {raw!r}.") from exc
            cells[key] = {"level": level, "method": method, "line_end": line, "value": observation}
    ordered = [cells.get((level, method), {"level": level, "method": method, "line_end": None, "value": None})
               for level in levels for method in methods]
    values = [c["value"] for c in ordered]
    if not any(v is not None for v in values):
        raise ValueError("No measured outcome for the named cells and filters.")
    return {"source": str(path), "level_column": level_column, "method_column": method_column,
            "outcome_column": outcome_column, "filters": dict(filters), "cells": ordered,
            "contrasts": crossed_effects(values[:2], values[2:])}


def value(text):
    if text == "?":
        return None
    try:
        return Fraction(text)
    except (ValueError, ZeroDivisionError) as exc:
        raise argparse.ArgumentTypeError("Use a finite number, a fraction, or ? for an unobserved cell.") from exc


def exact_json(number):
    if isinstance(number, Fraction):
        return number.numerator if number.denominator == 1 else str(number)
    raise TypeError(type(number).__name__)


def main():
    usage = ("%(prog)s events --total N --a A --b B [--either U] [--discordant D]\n"
             "       %(prog)s effects --first BASE CHANGED --second BASE CHANGED\n"
             "       %(prog)s effects-file TABLE --level COL L1 L2 --method COL BASE CHANGED --outcome COL [--where COL VALUE]")
    parser = argparse.ArgumentParser(description=__doc__, usage=usage)
    modes = parser.add_subparsers(dest="mode", required=True)
    events = modes.add_parser("events", help="Compute sharp overlap bounds and witness tables.")
    events.add_argument("--total", type=int, required=True, help="Size of the common population.")
    events.add_argument("--a", type=int, required=True, help="Units positive for A.")
    events.add_argument("--b", type=int, required=True, help="Units positive for B.")
    events.add_argument("--either", type=int, help="Units positive for at least one.")
    events.add_argument("--discordant", type=int, help="Units positive for exactly one.")
    effects = modes.add_parser("effects", help="Compute signed differences on one additive scale.")
    for level in ("first", "second"):
        effects.add_argument("--" + level, nargs=2, required=True, type=value,
                             metavar=("BASELINE", "CHANGED"), help="Use ? for a missing cell.")
    table = modes.add_parser("effects-file", help="Compare cells from a CSV or TSV and show their source lines.")
    table.add_argument("file", type=Path)
    table.add_argument("--level", nargs=3, required=True, metavar=("COLUMN", "FIRST", "SECOND"))
    table.add_argument("--method", nargs=3, required=True, metavar=("COLUMN", "BASELINE", "CHANGED"))
    table.add_argument("--outcome", required=True, help="Column containing numerical outcomes.")
    table.add_argument("--where", nargs=2, action="append", default=[], metavar=("COLUMN", "VALUE"),
                       help="Match an additional field exactly. Repeat for another field.")
    args = parser.parse_args()
    try:
        if args.mode == "events":
            result = event_counts(args.total, args.a, args.b, either=args.either, discordant=args.discordant)
        elif args.mode == "effects":
            result = crossed_effects(args.first, args.second)
        else:
            result = effects_from_table(args.file, args.level[0], args.level[1:],
                                        args.method[0], args.method[1:], args.outcome, args.where)
    except (ValueError, OSError, csv.Error) as exc:
        parser.error(str(exc))
    print(json.dumps(result, default=exact_json, indent=2))


if __name__ == "__main__":
    main()
