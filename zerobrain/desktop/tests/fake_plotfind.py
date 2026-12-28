"""plotfind.py's real main(), run against the fake United City records in test_plotfind.py, for ZeroBrain's
Rust end-to-end test (PLOT_FIND_CMD)."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [here, os.path.dirname(here)]

import landlookup as L  # noqa: E402
import plotfind as P  # noqa: E402
import plot_signals as OB  # noqa: E402
from test_plotfind import Site, fixture_signals  # noqa: E402

OB.signals = fixture_signals("uc")  # the saved real answer for the United City pin; no network in tests

if __name__ == "__main__":
    L.time.sleep = lambda s: None
    sys.exit(P.main(sys.argv[1:], make_browser=lambda profile, shot: Site()))
