"""Derive Linux eligibility from the actual test registry, shared by both producers."""
from field_suite import CASES,LINUX

def linux_needed(topics,cases=CASES):
    wanted=set(topics)
    return any(key in LINUX and (not wanted or topic in wanted)
               for key,(topic,*_) in cases.items())
