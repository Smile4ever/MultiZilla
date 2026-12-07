"""Test launcher: starts MultiZilla like MultiZilla.pyw, but also copies everything it
prints (including the Discord agent's messages) to dc_test.log next to this file."""
import os
import sys

os.environ["MZ_DC_DEBUG"] = "1"     # backend_dcweb logs every Discord event

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, ROOT)
_log = open(os.path.join(HERE, "dc_test.log"), "w", encoding="utf-8", buffering=1)
sys.stdout = sys.stderr = _log

from multizilla.ui import main  # noqa: E402

main()
