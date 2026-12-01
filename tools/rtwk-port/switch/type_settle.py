"""The switch's test timing (sp-page S): `h.t.type_text(..)` sends its chars at one instant, a
paste to the new composer (as in the oracle, a burst keeps its 120 ms Enter window after the flush).
An Enter pressed 10 ms after it is the paste's newline. A person's Enter comes later: this
puts `h.advance(100);` (the settle the kit's own `type_text` has) between a raw `type_text` and the
`press("enter")` or `press("tab")` that follows at once.

usage: python3 -I tools/rtwk-port/switch/type_settle.py FILE...   (idempotent, rewrites in place)
"""

import re
import sys

PATTERN = re.compile(
    r'^(?P<ind>[ \t]*)(?P<h>\w+)\.t\.type_text\((?P<arg>[^;\n]*)\);\n'
    r'(?P=ind)(?P=h)\.press\("(?P<key>enter|tab)"\);',
    re.M,
)


def settle(match):
    ind, h = match.group("ind"), match.group("h")
    return (
        f'{ind}{h}.t.type_text({match.group("arg")});\n'
        f"{ind}{h}.advance(100);\n"
        f'{ind}{h}.press("{match.group("key")}");'
    )


for path in sys.argv[1:]:
    text = open(path).read()
    out, n = PATTERN.subn(settle, text)
    if n:
        open(path, "w").write(out)
        print(f"{path}: {n}")
