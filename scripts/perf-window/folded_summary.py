#!/usr/bin/env python3
"""One line per folded-stacks file of a folder (the profile runs of #1104, DEV-127): the main thread's sampled time, per key, and
the share in the unlinked-mentions family (`Vault::unlinked_mentions` and what it calls: name_key, unicode normalisation,
lower-casing, substring search). A stack counts for the family when any of its frames has one of the names.
    folded_summary.py FOLDER [--keys 80] [--top N]
perf script gives the period of a sample in ns, so the numbers are time. """
import argparse
import collections
import glob
import os

FAMILY = ("unlinked_mentions", "name_key", "unicode_normalization", "to_lowercase", "StrSearcher", "lines_with_offsets", "memchr", "to_lower", "VaultCache")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder")
    ap.add_argument("--keys", type=int, default=80)
    ap.add_argument("--top", type=int, default=0, help="also print the N costliest frames outside the family")
    a = ap.parse_args()
    for f in sorted(glob.glob(os.path.join(a.folder, "*.folded"))):
        tot = fam = 0
        threads = collections.Counter()
        rest = collections.Counter()
        for line in open(f):
            stack, _, n = line.rstrip().rpartition(" ")
            n = int(n)
            fr = stack.split(";")
            threads[fr[0][:14]] += n
            if not (fr[0].startswith("shale") or fr[0] == "exe"):
                continue
            if fr[0].startswith("shale-b") or fr[0].startswith("shale-0"):
                tot += n
                if any(k in x for x in fr for k in FAMILY):
                    fam += n
                else:
                    for x in set(fr[1:]):
                        rest[x] += n
        name = os.path.basename(f)[:-7]
        others = {k: round(v / 1e6) for k, v in threads.most_common(5) if not k.startswith("shale-b") and not k.startswith("shale-0")}
        print(f"{name:34} main {tot / 1e6:7.0f} ms = {tot / 1e6 / a.keys:6.1f} ms/key; unlinked family {fam / 1e6:7.0f} ms ({100 * fam / max(tot, 1):3.0f} %); other threads ms {others}")
        for fn, n in rest.most_common(a.top):
            print(f"      {n / 1e6:8.0f} ms {n / 1e6 / a.keys:6.2f} ms/key  {fn[:130]}")


if __name__ == "__main__":
    main()
