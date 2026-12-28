# Find a plot (/plotfind)

Which dag(s) a private-project plot most likely sits on, from the least information, with free sources only.
Taught from MRA's plot-search playbook (United City run, 28 Dec 2026).

Best of all, the developer's layout plan (Bashundhara plan, 28 Dec): ask for it up front as a full-resolution PDF.
Where it draws dag lines, he reads the dag off it ("plan dag 19058") and ZeroBrain only looks up that dag's owners;
no estimate runs. Only what the plan itself draws counts, never its summary text. The plan's legend sizes are
fixed inputs: 10 katha = 72 x 100 ft, 5 katha = 50 x 72 ft, 4 katha = 45 x 64 ft, 3 katha = 36 x 60 ft
(1 katha = 720 sq ft); a guessed block depth is used only for other sizes.

With a plot number (the next best case, from the 28 Dec ground truth: United City sector 1, road 113, plot 12):
1. A plot's faces name its roads: "north face" means the road is on the plot's north side; two faces = a corner.
2. A known deed plot with the same road on the same face is in the same row; on the opposite face, across the road.
3. Plot numbers keep one parity per side and rise one way (read it from the deed's neighbours), so count by twos:
   04 to 12 is 4 plots east, about 88 m at 72 ft (22 m) a plot from the 10 katha legend size.
4. Search dags near the known plot's dags on the same side, nearest first, leaving out the dags across the road,
   the known plot's own dags and the owners he says aren't it.

Without a plot number, it asks first, in one message: the project (or district and upazila), the plot size in katha, the mouza and
one dag from a deed in the same block, which end (far from a block that isn't it, named by an owner or its dags,
or a corner), and a map pin if he has one.

What it does:
1. Reads DLRMS's free mutation dag search for the deed's dags +/- 6 (at most 30 searches a run) and finds where
   the run of records ends (a dag with no record).
2. Reads ownership: dags only the developer holds (unsold, or kept for a road), and names that repeat on
   neighbouring dags (one family's block, name match only).
3. Crosses out the blocks he says are not the target. For "far from", the far end of the run from those blocks;
   the corner sits on the last 2 or 3 recorded dags there. A block near the middle gives both ends, not a guess.
4. Checks the candidates' survey (BRS) records: the original holding, its total area, and government land.
5. With a pin, reads Google's free Open Buildings 2.5D Temporal data in a 400 m box around it (8 small reads,
   one a year, about 20 s): whether a building stood at the pin each year (with an "unsure" flag), how built-up
   and how fast-growing the area is, the neighbours' heights and floors, and buildings that fit the plot size.
   Limits: no plot lines, dags or owners; data stops mid-2023; a road reads as empty; about 1 in 7 empty calls
   is unsure. It never changes the dag answer. Needs, once: python3 -m pip install rasterio s2sphere scipy numpy.
6. Can run the Monte Carlo dag fit (plot_hunt) when the deeds give plot sizes and a plot-to-dag anchor.
7. Answers with the most likely dags, how sure, why, free map links at the pin (Google satellite, Esri Wayback,
   OpenStreetMap), the one free fact that would settle it, and the proof needed (developer's layout with dags,
   the mouza map, or the Tk 120 copy, which he orders himself).

The plot's own mouza (28 Dec: plot 12 is in Joar Sahara, while plots 04 and 34 next to it are in Boro Kathaldia):
it asks for the plot's own mouza and never carries a neighbour's mouza or dags over, because each mouza numbers
its dags on its own. A deed's own mouza goes after its dags ("known 04 dags 19056 north 113 in Boro Kathaldia").
When the plot's mouza has no deed in the row, it searches a rare full owner name from the neighbouring deeds'
records in the plot's own mouza; the record that comes back names a dag near the mouza line, and it searches
around that dag (very low confidence: a name match only). "mouza unknown" searches the project's mouzas and says
which it could and couldn't search. Joar Sahara is listed under the Cantonment revenue circle on DLRMS.

Rules it keeps (from the run's mistakes): deeds and sketches before maps; never name a road from a pin; ask which
end and which neighbours to exclude up front; a developer-only dag may be road land; owner names are "name match
only"; a check counts only if it uses a number not taken from the answer.

Guardrails: read only, through landlookup.py's browser (cart, payment, sign-in and application pages blocked);
one lookup at a time, 30 searches an hour; nothing signed in to, sent, ordered or paid; owner names go only into
his reply and are not saved.
