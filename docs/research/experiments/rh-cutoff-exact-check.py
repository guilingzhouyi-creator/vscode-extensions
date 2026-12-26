from bisect import bisect_right
from fractions import Fraction
from itertools import accumulate
from math import gcd
from random import Random

random = Random(20261128)
cases = 0
for size in range(80):
    keys = sorted(random.sample(range(1, 101), size))
    weights = [random.randint(0, 20) for key in keys]
    inverse_mass = list(accumulate((Fraction(weight, key) for key, weight in zip(keys, weights)), initial=0))
    mass = list(accumulate(weights, initial=0))
    for cutoff in [Fraction(1, 3), Fraction(1), Fraction(103, 2), Fraction(125), *map(Fraction, keys)]:
        end = bisect_right(keys, cutoff)
        direct = sum(weight * max(0, Fraction(1, key) - 1 / cutoff) for key, weight in zip(keys, weights))
        assert direct == inverse_mass[end] - mass[end] / cutoff
        cases += 1
print(f'{cases} exact rational cutoff comparisons passed')


def compare_two_cutoffs(modulus, full_modulus, short_cutoff, long_cutoff):
    units = {value for value in range(full_modulus) if gcd(value, full_modulus) == 1}
    assert full_modulus % modulus == 0
    assert all((value in units) == (gcd(value, modulus) == 1) for value in range(full_modulus))
    primary = sorted(value for value in units if value % modulus == 1)
    secondary = set(sorted(value for value in units if value % modulus == modulus - 1)[::2])
    assert primary and secondary and not (set(primary) & secondary)
    weights = [0, *(random.randint(0, 20) for _ in range(long_cutoff + 12))]
    lhs = Fraction(0)
    for place in primary:
        for key, weight in enumerate(weights[1:], 1):
            residue = -key % full_modulus
            action = residue if residue in units else 1
            cutoff = short_cutoff if (action * place) % full_modulus in secondary else long_cutoff
            lhs += weight * max(0, Fraction(1, key) - Fraction(1, cutoff))

    baseline = Fraction(0)
    correction = Fraction(0)
    for key, weight in enumerate(weights[1:], 1):
        short_value = max(0, Fraction(1, key) - Fraction(1, short_cutoff))
        long_value = max(0, Fraction(1, key) - Fraction(1, long_cutoff))
        baseline += weight * long_value
        if key % modulus == 1:
            correction += weight * (short_value - long_value)
    assert lhs == len(primary) * baseline + len(secondary) * correction


fiber_cases = 0
for modulus, full_modulus in [(4, 16), (6, 54), (12, 48), (12, 108)]:
    for short_cutoff in range(2, 14):
        for extension in (0, 1, 10):
            compare_two_cutoffs(modulus, full_modulus, short_cutoff, short_cutoff + extension)
            fiber_cases += 1
print(f'{fiber_cases} exact rational two-cutoff fiber comparisons passed')
