from bisect import bisect_left
from itertools import product
from random import Random
from time import perf_counter_ns
import json
import statistics


def tent(weight_by_n, start, width):
    return sum(weight * max(0, width - abs(n - start - width))
               for n, weight in weight_by_n.items())


def tent_slice(keys, weight_by_n, start, width):
    peak = start + width
    left = bisect_left(keys, start)
    right = bisect_left(keys, peak + width)
    return sum(weight_by_n[key] * (width - abs(key - peak)) for key in keys[left:right])


def make_tent_index(weight_by_n):
    keys = sorted(weight_by_n)
    mass = [0]
    moment = [0]
    for n in keys:
        mass.append(mass[-1] + weight_by_n[n])
        moment.append(moment[-1] + n * weight_by_n[n])
    return keys, mass, moment


def query_tent(index, start, width):
    keys, mass, moment = index
    peak = start + width
    end = peak + width
    left, middle, right = (bisect_left(keys, t) for t in (start, peak, end))
    return (moment[middle] - moment[left] - start * (mass[middle] - mass[left])
            + end * (mass[right] - mass[middle]) - (moment[right] - moment[middle]))


def topological_certificate(vertices, edges, order):
    if len(order) != len(vertices) or set(order) != vertices:
        return None
    rank = {vertex: position for position, vertex in enumerate(order)}
    return rank if all(rank[u] < rank[v] for u, v in edges) else None


def cycle_oracle(vertices, edges):
    pending = {vertex: 0 for vertex in vertices}
    children = {vertex: [] for vertex in vertices}
    for u, v in edges:
        pending[v] += 1
        children[u].append(v)
    queue = [vertex for vertex in vertices if pending[vertex] == 0]
    for vertex in queue:
        for child in children[vertex]:
            pending[child] -= 1
            if pending[child] == 0:
                queue.append(child)
    return len(queue) != len(vertices)


def prepare_possible_masks(clauses, feature_count):
    with_feature = [0] * feature_count
    for clause_index, clause in enumerate(clauses):
        for feature in clause:
            with_feature[feature] |= 1 << clause_index
    return (1 << len(clauses)) - 1, with_feature


def possible_oracle(clauses, absent):
    return sum(1 << i for i, clause in enumerate(clauses) if clause.isdisjoint(absent))


def possible_indexed(index, absent):
    possible, with_feature = index
    for feature in absent:
        possible &= ~with_feature[feature]
    return possible


def cell_keys(box):
    low, high = box
    return (x * 73856093 ^ y * 19349663 ^ z * 83492791
            for x, y, z in product(*(range(p, q + 1) for p, q in zip(low, high))))


def ordered_plan(grid, box):
    return tuple(bucket for key in cell_keys(box) if (bucket := grid.get(key)) is not None)


def collect(buckets, listeners, origin, query_radius):
    seen = set()
    targets, dead = [], []
    for bucket in buckets:
        for token in bucket:
            if token in seen or token not in listeners:
                continue
            seen.add(token)
            center, radius, valid = listeners[token]
            if not valid:
                dead.append(token)
                continue
            distance = sum((a - b) ** 2 for a, b in zip(center, origin))
            if distance <= (query_radius + radius) ** 2:
                targets.append(token)
    return targets, dead


def collect_current(grid, box, listeners, origin, radius):
    return collect((bucket for key in cell_keys(box) if (bucket := grid.get(key)) is not None),
                   listeners, origin, radius)


def verify():
    random = Random(20261128)
    tent_cases = 0
    for dataset in range(80):
        weights = {n: random.randint(-20, 20) for n in random.sample(range(-50, 51), dataset)}
        index = make_tent_index(weights)
        for start, width in product(range(-54, 55, 4), (0, 1, 2, 9, 63)):
            expected = tent(weights, start, width)
            assert expected == query_tent(index, start, width)
            assert expected == tent_slice(index[0], weights, start, width)
            tent_cases += 1
    graph_cases = 0
    vertices = set(range(4))
    forward = list(product(sorted(vertices), repeat=2))
    for fingerprint in range(1 << len(forward)):
        edges = {edge for bit, edge in enumerate(forward) if fingerprint & (1 << bit)}
        accepted = topological_certificate(vertices, edges, range(4)) is not None
        assert not accepted or not cycle_oracle(vertices, edges)
        graph_cases += 1
    assert topological_certificate(vertices, {(0, 1), (1, 2)}, (0, 1, 2, 3)) is not None
    assert topological_certificate(vertices, {(3, 0)}, (0, 1, 2, 3)) is None
    assert not cycle_oracle(vertices, {(3, 0)})
    assert topological_certificate(vertices, set(), (0, 0, 2, 3)) is None
    clauses = [set(), {0}, {0, 1}, {2, 3}, {0, 2}, {1, 3}]
    mask_index = prepare_possible_masks(clauses, 4)
    mask_cases = 0
    for states in product((0, 1, 2), repeat=4):
        absent = {i for i, state in enumerate(states) if state == 0}
        possible = possible_indexed(mask_index, absent)
        assert possible == possible_oracle(clauses, absent)
        unknown = [i for i, state in enumerate(states) if state == 1]
        confirmed = {i for i, state in enumerate(states) if state == 2}
        for extension in product((0, 1), repeat=len(unknown)):
            present = confirmed | {i for i, bit in zip(unknown, extension) if bit}
            assert all(not clause <= present or possible & (1 << i)
                       for i, clause in enumerate(clauses))
            mask_cases += 1
    wide = [{i % 4} for i in range(66)]
    assert possible_indexed(prepare_possible_masks(wide, 4), {0, 1}) == possible_oracle(wide, {0, 1})
    grid_cases = 0
    for _ in range(500):
        box = ((-4, -4, -4), (4, 4, 4))
        keys = list(cell_keys(box))
        assert len(set(keys)) < len(keys)
        grid = {key: [random.randrange(35) for _ in range(4)] for key in random.sample(keys, 30)}
        listeners = {token: (tuple(random.randint(-8, 8) for _ in range(3)), random.randrange(4), token % 5 != 0)
                     for token in range(31)}
        plan = ordered_plan(grid, box)
        for origin, radius in (((0, 0, 0), 0), ((0, 0, 0), 6), ((2, -1, 1), 6)):
            assert collect(plan, listeners, origin, radius) == collect_current(grid, box, listeners, origin, radius)
            grid_cases += 1
        next(iter(grid.values())).append(30)
        listeners[30] = ((1, 0, 0), 0, True)
        assert collect(plan, listeners, (0, 0, 0), 1) == collect_current(grid, box, listeners, (0, 0, 0), 1)
        grid_cases += 1
    return dict(tent_cases=tent_cases, exhaustive_directed_graphs=graph_cases,
                ternary_feature_completions=mask_cases, spatial_order_cases=grid_cases)


def median_us(task, repetitions=9):
    measurements = []
    for _ in range(repetitions):
        start = perf_counter_ns()
        task()
        measurements.append((perf_counter_ns() - start) / 1000)
    return round(statistics.median(measurements), 1)


def measure():
    random = Random(20261128)
    weights = {n: random.randint(1, 30) for n in random.sample(range(50000), 5000)}
    windows = [(random.randrange(48000), random.randrange(400)) for _ in range(150)]
    index = make_tent_index(weights)
    box = ((-4, -4, -4), (4, 4, 4))
    keys = list(cell_keys(box))
    grid = {key: [token] for token, key in enumerate(sorted(set(keys))[::20])}
    listeners = {token: ((token % 9, 0, 0), token % 2, token % 5 != 0) for token in range(len(grid))}
    plan = ordered_plan(grid, box)
    origins = [(i % 3, 0, 0) for i in range(150)]
    direct_windows = lambda: [tent(weights, start, width) for start, width in windows]
    sliced_windows = lambda: [tent_slice(index[0], weights, start, width) for start, width in windows]
    indexed_windows = lambda: [query_tent(index, start, width) for start, width in windows]
    direct_boxes = lambda: [collect_current(grid, box, listeners, origin, 31) for origin in origins]
    replay_boxes = lambda: [collect(plan, listeners, origin, 31) for origin in origins]
    assert direct_windows() == sliced_windows() == indexed_windows()
    assert direct_boxes() == replay_boxes()
    return dict(tent_build_us=median_us(lambda: make_tent_index(weights)),
                tent_scan_150_us=median_us(direct_windows), tent_slice_150_us=median_us(sliced_windows),
                tent_index_150_us=median_us(indexed_windows),
                spatial_probes_per_query=len(keys), spatial_occupied_visits_per_query=len(plan),
                spatial_plan_build_us=median_us(lambda: ordered_plan(grid, box)),
                spatial_scan_150_us=median_us(direct_boxes), spatial_replay_150_us=median_us(replay_boxes))


if __name__ == '__main__':
    print(json.dumps(dict(checks=verify(), synthetic_medians=measure()), indent=2))
