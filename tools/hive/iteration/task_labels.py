"""Validate agent response filenames, not the more general queue IDs."""
import re


def validate_task_labels(labels):
    invalid = [
        f"#{index} {label!r}" for index, label in enumerate(labels, 1)
        if not isinstance(label, str) or not re.fullmatch(r'[a-z0-9_-]+', label)
    ]
    if invalid:
        raise ValueError(
            "Invalid agent task label(s) " + ", ".join(invalid)
            + ". Use a nonempty label containing only lowercase ASCII letters (a-z), digits (0-9), '_' or '-'."
        )
