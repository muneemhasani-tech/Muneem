"""rajuk.py's real main(), run against the fake RAJUK site in test_rajuk.py, for ZeroBrain's Rust tests (RAJUK_LOOKUP_CMD)."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [here, os.path.dirname(here)]

import rajuk as R  # noqa: E402
from test_rajuk import Site  # noqa: E402

if __name__ == "__main__":
    R.time.sleep = lambda s: None
    sys.exit(R.main(sys.argv[1:], make_browser=lambda profile: Site()))
