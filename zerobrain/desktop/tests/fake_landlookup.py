"""landlookup.py's real main(), run against the fake DLRMS from test_land_stress.py. ZeroBrain's Rust tests call
this through LAND_LOOKUP_CMD to simulate a whole /landlook, from his message to the answer, with no network."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [here, os.path.dirname(here)]

import landlookup as L  # noqa: E402
from test_land_stress import Site  # noqa: E402


class FakeBrowser(Site):
    def __init__(self, profile, shot):
        super().__init__(down=9 if os.environ.get("LAND_FAKE_DOWN") else 0)

    def close(self):
        pass


if __name__ == "__main__":
    L.time.sleep = lambda s: None  # no real waiting between retries
    sys.exit(L.main(sys.argv[1:], make_browser=FakeBrowser))
