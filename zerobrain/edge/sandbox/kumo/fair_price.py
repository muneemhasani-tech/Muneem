# ZeroBrain sandbox: a fair asking price per sqft for one flat, from the other flats MRA has seen, with
# NVIDIA's Kumo Tabular model (open weights, runs on CPU). Kumo learns from the rows it is given at the moment
# it is asked, so every flat added to the file (/sold, new listings) makes the next answer better; there is no
# training step and nothing leaves the laptop.
#
# Run: python fair_price.py <flats file> <area code> <sqft> [times posted]
# The flats file is private (MRA prices): one line "AREA,sqft,price_in_thousands,times_posted;..." or one row a line.
# Prints one JSON object. With the Kumo package missing it still answers, from the area median (model "median").
import json, os, sys, statistics


def rows_of(path):
    text = open(path).read().replace("\n", ";")
    out = []
    for r in text.split(";"):
        p = [x.strip() for x in r.split(",")]
        if len(p) >= 3 and p[1] and p[2]:
            try:
                sqft, price_k = float(p[1]), float(p[2])
                times = float(p[3]) if len(p) > 3 and p[3] else 1.0
            except ValueError:
                continue
            if sqft > 0 and price_k > 0:
                out.append((p[0].upper(), sqft, price_k * 1000 / sqft, times))
    return out


def main():
    path, area, sqft = sys.argv[1], sys.argv[2].upper(), float(sys.argv[3])
    times = float(sys.argv[4]) if len(sys.argv) > 4 else 1.0
    rows = rows_of(path)
    same = [r[2] for r in rows if r[0] == area]
    base = statistics.median(same) if same else (statistics.median([r[2] for r in rows]) if rows else None)
    out = {"n": len(rows), "area_n": len(same), "area_median": base, "model": "median",
           "rate_mid": base, "rate_low": None, "rate_high": None}
    if len(rows) >= 10:
        try:
            import numpy as np, pandas as pd, torch
            from sdm import Stype, TableTensor, Task
            from sdm.models import KumoTabular
            X = pd.DataFrame({"area": pd.Categorical([r[0] for r in rows] + [area]),
                              "sqft": [r[1] for r in rows] + [sqft],
                              "times_posted": [r[3] for r in rows] + [times]})
            st = {"area": Stype.categorical, "sqft": Stype.numerical, "times_posted": Stype.numerical}
            y = torch.tensor(np.log([r[2] for r in rows]), dtype=torch.float32).unsqueeze(-1)
            m = KumoTabular(task=Task.regression, size="small", device="cpu", pretrained=not os.environ.get("KUMO_SMOKE"))
            m.fit(TableTensor.from_pandas(X.iloc[:-1], st), y, num_estimators=4)
            q = m.predict(TableTensor.from_pandas(X.iloc[[-1]], st)).to_pandas().iloc[0]
            pick = lambda *names: next((float(q[n]) for n in names if n in q.index), None)
            mid = pick("q500")
            if mid is not None:
                lo, hi = pick("q250", "q200", "q100"), pick("q750", "q800", "q900")
                out.update(model="kumo", rate_mid=float(np.exp(mid)),
                           rate_low=float(np.exp(lo)) if lo is not None else None,
                           rate_high=float(np.exp(hi)) if hi is not None else None)
        except Exception as e:  # missing package, weights not downloaded, a changed API: say so, keep the median
            out["kumo_error"] = str(e)[:200]
    print(json.dumps(out))


if __name__ == "__main__":
    main()
