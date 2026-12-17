"""Smoke tests for the standard-library reference oracle scripts in tests/oracle/."""
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]


def load_script(relative):
    path = REPOSITORY / 'tests' / 'oracle' / Path(relative).name
    spec = importlib.util.spec_from_file_location(path.stem, path)
    module = importlib.util.module_from_spec(spec)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = previous
    return module


class EvalStatsTests(unittest.TestCase):
    def test_reliability_multiplicity_and_evalues(self):
        stats = load_script('research-analyze/scripts/eval_stats.py')
        rel = stats.reliability(10, 6, 1)
        self.assertEqual(rel['pass_at_k_unbiased']['exact'], '3/5')
        self.assertAlmostEqual(rel['pass_pow_k_iid'], 0.6)
        mult = stats.multiplicity([0.01, 0.04, 0.03])
        self.assertEqual([item['reject_holm'] for item in mult['results']], [True, False, False])
        self.assertEqual([item['reject_bh'] for item in mult['results']], [True, True, True])
        ev = stats.evalue_combine([2.0, 10.0], alpha=0.05)
        self.assertAlmostEqual(ev['sequential_or_independent_product']['e_product'], 20.0)
        self.assertTrue(ev['sequential_or_independent_product']['reject'])


class TwoByTwoTests(unittest.TestCase):
    def test_partial_record_bounds_and_crossed_effects(self):
        tb = load_script('research-analyze/scripts/two_by_two.py')
        bounded = tb.event_counts(100, 40, 30)
        self.assertEqual(bounded['both_range'], [0, 30])
        observed = tb.event_counts(100, 40, 30, either=55)
        self.assertEqual(observed['both_range'], [15, 15])
        effects = tb.crossed_effects(
            (tb.Fraction(1, 2), tb.Fraction(3, 4)),
            (tb.Fraction(1, 2), tb.Fraction(1)),
        )
        self.assertEqual(effects['changed_minus_baseline_at_fixed_level']['first'], tb.Fraction(1, 4))
        self.assertEqual(effects['additive_interaction'], tb.Fraction(1, 4))


class TableProbeTests(unittest.TestCase):
    def test_counts_repeated_keys_and_join_size(self):
        probe = load_script('research-analyze/scripts/table_probe.py')
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            left_path = root / 'left.csv'
            left_path.write_text('id,value\na,1\na,2\n', encoding='utf-8')
            right_path = root / 'right.csv'
            right_path.write_text('id,label\na,x\na,y\nb,z\n', encoding='utf-8')
            left, left_keys = probe.read_table(left_path, keys=['id'])
            right, right_keys = probe.read_table(right_path, keys=['id'])
            join = probe.join_counts(left, left_keys, right, right_keys)
        self.assertEqual(left['rows'], 2)
        self.assertEqual(left['key']['repeated_keys'], 1)
        self.assertEqual(join['inner_join_rows'], 4)
        self.assertEqual(join['unmatched_right_rows'], 1)
        self.assertEqual(join['distinct_many_to_many_keys'], 1)


if __name__ == '__main__':
    unittest.main()
