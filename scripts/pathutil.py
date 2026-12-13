"""Path helpers shared by the build scripts."""
from __future__ import annotations

import os


def display_path(path: str, start: str) -> str:
    """``path`` relative to ``start`` for display or manifests.

    Windows cannot express a path relative to a start on another drive, so ``relpath``
    raises ``ValueError`` there (a temp dir on D: beside a repo on E:). In that case
    return the absolute path, which is still a valid reference.
    """
    absolute = os.path.abspath(path)
    try:
        return os.path.relpath(absolute, start)
    except ValueError:
        return absolute
