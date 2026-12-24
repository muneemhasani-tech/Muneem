# SANDBOX: can NVIDIA Kumo Tabular guess a flat's asking price per sqft from the other flats?
# Leave-one-out over every flat; the simple rule to beat is the median price per sqft of the other flats in the same area.
# Input: a text file "AREA,sqft,price_in_thousands,times_posted;..." (kept out of the repo: MRA prices stay private).
# Run:  python test_price.py flats.txt [small|medium|large]
import os, sys, time, numpy as np, pandas as pd, torch
from sdm import Stype, TableTensor, Task
from sdm.models import KumoTabular

rows = [r.split(",") for r in open(sys.argv[1]).read().strip().split(";") if r]
f = pd.DataFrame(rows, columns=["area", "sqft", "price_k", "times"])
f["sqft"] = f.sqft.astype(float); f["rate"] = f.price_k.astype(float) * 1000 / f.sqft; f["times"] = f.times.astype(float)
print("flats:", len(f), "areas:", f.area.nunique())
X = pd.DataFrame({"area": f.area.astype("category"), "sqft": f.sqft, "times_posted": f.times})
# Kumo needs each column's kind (sdm 0.4): the area is a category, the rest are numbers
ST = {"area": Stype.categorical, "sqft": Stype.numerical, "times_posted": Stype.numerical}
y = np.log(f.rate.values)

t0 = time.time()
size = sys.argv[2] if len(sys.argv) > 2 else "small"
# KUMO_SMOKE=1: random weights, no download; only checks the script runs end to end
model = KumoTabular(task=Task.regression, size=size, device="cpu", pretrained=not os.environ.get("KUMO_SMOKE"))
print("model loaded in %.0f s" % (time.time() - t0))

def median_of(out):
    try:
        df = out.to_pandas()
        return float(df["q500"].iloc[0])
    except Exception:
        a = np.asarray(out.numerical if hasattr(out, "numerical") else out, dtype=float).ravel()
        return float(np.median(a))

pk, pb = [], []
t0 = time.time()
for i in range(len(f)):
    tr = [j for j in range(len(f)) if j != i]
    model.fit(TableTensor.from_pandas(X.iloc[tr], ST), torch.tensor(y[tr], dtype=torch.float32).unsqueeze(-1), num_estimators=4)
    pk.append(np.exp(median_of(model.predict(TableTensor.from_pandas(X.iloc[[i]], ST)))))
    same = f.rate.iloc[tr][f.area.iloc[tr] == f.area.iloc[i]]
    pb.append(same.median() if len(same) else f.rate.iloc[tr].median())
print("time: %.0f s for %d guesses" % (time.time() - t0, len(f)))
err = lambda p: np.abs(np.array(p) - f.rate.values) / f.rate.values
ek, eb = err(pk), err(pb)
print("RESULT typical miss: Kumo %.0f%%, area average %.0f%%" % (100 * np.median(ek), 100 * np.median(eb)))
print("RESULT within 15%%: Kumo %d of %d, area average %d of %d" % ((ek <= .15).sum(), len(f), (eb <= .15).sum(), len(f)))
print("RESULT Kumo closer on %d of %d flats" % ((ek < eb).sum(), len(f)))
print(pd.DataFrame({"area": f.area, "kumo": ek, "avg": eb}).groupby("area").agg(n=("kumo", "size"), kumo=("kumo", "median"), avg=("avg", "median")).mul({"n": 1, "kumo": 100, "avg": 100}).round().to_string())
