#!/usr/bin/env python3
"""The processed token tables of the Pygments lexers `src/highlight/` ports.

Shared by the generators that read those tables: both number the rules of a
table here, so a rule has one number in the fixture and in the port.

Print the size of each table, and fail when one is not that of Pygments 2.21.0:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/pygments_tables.py
"""

from __future__ import annotations

from collections.abc import Callable
from functools import cache
from importlib.metadata import version

assert version("pygments") == "2.21.0", version("pygments")

from pygments.lexer import RegexLexer, _This  # noqa: E402
from pygments.lexers.c_cpp import CLexer  # noqa: E402
from pygments.lexers.python import (  # noqa: E402
    PythonLexer,
    PythonTracebackLexer,
    _PythonConsoleLexerBase,
)
from pygments.token import _TokenType  # noqa: E402

# A rule slot: pattern text, flags, action signature, new state.
Slot = tuple[str, int, tuple, object]

# The tables by the name the port gives them.
TABLES: dict[str, type[RegexLexer]] = {
    "python": PythonLexer,
    "pycon-base": _PythonConsoleLexerBase,
    "pytb": PythonTracebackLexer,
    "c": CLexer,
}
# States, slots, unique patterns, unique rules.
COUNTS = {
    "python": (49, 437, 85, 94),
    "pycon-base": (3, 11, 10, 11),
    "pytb": (3, 15, 14, 14),
    "c": (14, 255, 64, 72),
}


# Empty matches in a row after which a lexer is taken to stand still. Every
# loop that ends pops or pushes a few states between two characters.
STANDSTILL = 1000


class EndlessLoop(Exception):
    """A lexer changes its state for ever without reading a character."""


def action_signature(action: object) -> tuple:
    """A rule's action as a value two equal actions share.

    `("none",)`; `("token", type name)`; `("bygroups", (signature, ...))`;
    `("using", "this" or a lexer class's name, state stack or None)`.
    """
    if action is None:
        return ("none",)
    if type(action) is _TokenType:
        return ("token", str(action))
    cells = dict(
        zip(action.__code__.co_freevars, (cell.cell_contents for cell in action.__closure__))
    )
    if action.__qualname__.startswith("bygroups."):
        return ("bygroups", tuple(action_signature(group) for group in cells["args"]))
    assert action.__qualname__.startswith("using."), action
    assert not cells["kwargs"], cells
    # The closure of `using(this)` does not hold `_other`.
    other = cells.get("_other")
    name = "this" if other is None or isinstance(other, _This) else other.__name__
    stack = cells["gt_kwargs"].get("stack")
    return ("using", name, None if stack is None else tuple(stack))


def slot(match: Callable, action: object, new_state: object) -> Slot:
    """The slot of one entry of a processed state (`match` is a pattern's bound method)."""
    pattern = match.__self__
    return (pattern.pattern, pattern.flags, action_signature(action), new_state)


def tables(cls: type[RegexLexer]) -> list[tuple[str, list[Slot]]]:
    """The processed states of `cls` in dictionary order, each its name and its slots."""
    cls()  # The first instance processes the token definitions.
    return [(state, [slot(*rule) for rule in rules]) for state, rules in cls._tokens.items()]


@cache
def unique_rules(cls: type[RegexLexer]) -> dict[Slot, int]:
    """The number of each unique slot of `cls`, from 0 in order of first appearance."""
    numbers: dict[Slot, int] = {}
    for _state, slots in tables(cls):
        for entry in slots:
            numbers.setdefault(entry, len(numbers))
    return numbers


def instrument(lexer: RegexLexer) -> set[int]:
    """Make this instance record its matches: the set returned gains the number of every
    unique rule that matches from now on.

    `using(this)` runs the same instance, so the rules matched below it are recorded.
    `using(PythonLexer)` of the traceback lexer builds a new instance for each match, and
    the rules matched below it are not recorded: the engine of the port does not record
    them either.

    The instance raises `EndlessLoop` where Pygments would never return.
    """
    numbers = unique_rules(type(lexer))
    hits: set[int] = set()
    empty_matches = 0

    def recording(match: Callable, number: int) -> Callable:
        def matcher(text: str, position: int) -> object:
            nonlocal empty_matches
            found = match(text, position)
            if found:
                hits.add(number)
                empty_matches = 0 if found.end() > position else empty_matches + 1
                if empty_matches > STANDSTILL:
                    raise EndlessLoop(text)
            return found

        return matcher

    lexer._tokens = {
        state: [(recording(rule[0], numbers[slot(*rule)]), *rule[1:]) for rule in rules]
        for state, rules in type(lexer)._tokens.items()
    }
    return hits


def counts(cls: type[RegexLexer]) -> tuple[int, int, int, int]:
    """States, slots, unique patterns (with their flags), unique rules."""
    states = tables(cls)
    slots = [entry for _state, entries in states for entry in entries]
    return (
        len(states),
        len(slots),
        len({entry[:2] for entry in slots}),
        len(unique_rules(cls)),
    )


def check_counts() -> None:
    for name, cls in TABLES.items():
        assert counts(cls) == COUNTS[name], (name, counts(cls), COUNTS[name])


def main() -> int:
    check_counts()
    for name, cls in TABLES.items():
        states, slots, patterns, rules = counts(cls)
        print(
            f"{name} ({cls.__name__}): {states} states, {slots} slots, "
            f"{patterns} unique patterns, {rules} unique rules"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
