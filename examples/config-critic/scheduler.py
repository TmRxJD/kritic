"""Minimal application with one canonical resolver and two actual consumers."""

import os

SCAN_DELAY_DEFAULT = 0


def resolve_delay():
    raw = os.getenv("EXAMPLE_SCAN_DELAY")
    if raw is None:
        return SCAN_DELAY_DEFAULT, ["default"]
    return int(raw), ["default", "env"]


def schedule_seconds(seconds):
    return {"semantic_key": "scan.delay", "unit": "s", "value": seconds}


def schedule_milliseconds(milliseconds):
    return {"semantic_key": "scan.delay", "unit": "ms", "value": milliseconds}


def run(role):
    effective, present_sources = resolve_delay()
    if role == "left":
        consumed = schedule_seconds(effective)
    else:
        consumed = schedule_milliseconds(effective * 1000)
    return effective, present_sources, consumed
