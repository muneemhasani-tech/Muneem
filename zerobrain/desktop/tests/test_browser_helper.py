"""The write guard of ZeroBrain's own browser (deploy/browser_helper.py), without starting a browser."""
import importlib.util
import pathlib

spec = importlib.util.spec_from_file_location("browser_helper", pathlib.Path(__file__).resolve().parents[2] / "deploy" / "browser_helper.py")
bh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bh)
check = bh.write_check


def test_plain_clicks_and_typing_go_ahead():
    assert check("Show phone number", "BUTTON", False, {"do": "click"}, []) is None
    assert check("Search", "INPUT", False, {"do": "type", "text": "Uttara"}, []) is None
    assert check("Publish your ad", "A", False, {"do": "click"}, []) is None, "a link only opens a page"


def test_save_buttons_need_a_job_that_lists_them_and_a_write_step():
    assert check("Save", "BUTTON", False, {"do": "click"}, []) is not None, "the chat tool can never save"
    assert check("Save", "BUTTON", False, {"do": "click"}, ["Save"]) is not None, "listed, but the step isn't a save"
    assert check("Save", "BUTTON", False, {"do": "click", "write": True}, []) is not None, "a save step, but the job lists no saves"
    assert check("Save", "BUTTON", False, {"do": "click", "write": True}, ["Save"]) is None
    assert check("  save ", "BUTTON", False, {"do": "click", "write": True}, ["Save"]) is None
    assert check("Publish", "BUTTON", False, {"do": "click", "write": True}, ["Save"]) is not None, "only the listed words"


def test_payment_and_delete_buttons_are_refused_whatever_a_job_says():
    for label in ["Pay now", "Buy", "Place order", "Delete", "Checkout"]:
        assert check(label, "BUTTON", False, {"do": "click", "write": True}, [label]) is not None, label


def test_a_save_step_on_something_that_is_not_a_save_is_refused():
    assert check("Cancel", "BUTTON", False, {"do": "click", "write": True}, ["Save"]) is not None


def test_forms_that_post():
    assert check("Send", "BUTTON", True, {"do": "click"}, []) is not None
    assert check("Message", "TEXTAREA", True, {"do": "type", "text": "hi"}, []) is not None, "no typing into a posting form for the chat tool"
    assert check("Description", "TEXTAREA", True, {"do": "type", "text": "hi"}, ["Save"]) is None, "a change job may fill the field"
    assert check("Description", "TEXTAREA", True, {"do": "type", "text": "hi", "enter": True}, ["Save"]) is not None, "Enter would send it"
