"""The compile corpus: one program, written in four languages, at any size.

A program is `units` copies of the same small unit (a record, a sum type, five functions) with
different constants, plus a `main` that threads one number through all of them and prints it. The
harness runs all four and refuses to report a time unless they print the same number, so the
programs are equivalent by test and not by assertion.
"""

from string import Template

UNITS_PER_GROUP = 16

UNIT = {
    "tato": """\
/// One priced line, unit $i.
type Line$i = { price: Int, qty: Int, rate: Int }

type Fee$i = Flat$i(Int) | Scaled$i(Int, Int) | Waived$i

fn make_line_$i(seed: Int) -> Line$i {
  Line$i { price: seed + $a, qty: seed / $b + $c, rate: $d }
}

fn line_total_$i(line: Line$i) -> Int {
  let gross = line.price * line.qty;
  let fee = gross * line.rate / 100;
  if fee > $e { gross + $e } else { gross + fee }
}

fn pick_fee_$i(total: Int) -> Fee$i {
  if total > $f {
    Scaled$i(total, $b)
  } else if total > $c {
    Flat$i($a)
  } else {
    Waived$i
  }
}

fn fee_value_$i(fee: Fee$i) -> Int {
  match fee {
    Flat$i(cents) => cents,
    Scaled$i(cents, by) => cents / by,
    Waived$i => 0
  }
}

fn unit_$i(seed: Int) -> Int {
  let total = line_total_$i(make_line_$i(seed));
  let sum = total + fee_value_$i(pick_fee_$i(total));
  sum - sum / 1009 * 1009
}
""",
    "python": '''\
@dataclass(frozen=True)
class Line$i:
    """One priced line, unit $i."""

    price: int
    qty: int
    rate: int


@dataclass(frozen=True)
class Flat$i:
    cents: int


@dataclass(frozen=True)
class Scaled$i:
    cents: int
    by: int


@dataclass(frozen=True)
class Waived$i:
    pass


Fee$i = Flat$i | Scaled$i | Waived$i


def make_line_$i(seed: int) -> Line$i:
    return Line$i(price=seed + $a, qty=seed // $b + $c, rate=$d)


def line_total_$i(line: Line$i) -> int:
    gross = line.price * line.qty
    fee = gross * line.rate // 100
    return gross + $e if fee > $e else gross + fee


def pick_fee_$i(total: int) -> Fee$i:
    if total > $f:
        return Scaled$i(total, $b)
    if total > $c:
        return Flat$i($a)
    return Waived$i()


def fee_value_$i(fee: Fee$i) -> int:
    match fee:
        case Flat$i(cents):
            return cents
        case Scaled$i(cents, by):
            return cents // by
        case Waived$i():
            return 0


def unit_$i(seed: int) -> int:
    total = line_total_$i(make_line_$i(seed))
    return (total + fee_value_$i(pick_fee_$i(total))) % 1009
''',
    "typescript": """\
/** One priced line, unit $i. */
interface Line$i {
  price: number;
  qty: number;
  rate: number;
}

type Fee$i =
  | { kind: "flat"; cents: number }
  | { kind: "scaled"; cents: number; by: number }
  | { kind: "waived" };

function makeLine$i(seed: number): Line$i {
  return { price: seed + $a, qty: Math.trunc(seed / $b) + $c, rate: $d };
}

function lineTotal$i(line: Line$i): number {
  const gross = line.price * line.qty;
  const fee = Math.trunc((gross * line.rate) / 100);
  return fee > $e ? gross + $e : gross + fee;
}

function pickFee$i(total: number): Fee$i {
  if (total > $f) return { kind: "scaled", cents: total, by: $b };
  if (total > $c) return { kind: "flat", cents: $a };
  return { kind: "waived" };
}

function feeValue$i(fee: Fee$i): number {
  switch (fee.kind) {
    case "flat":
      return fee.cents;
    case "scaled":
      return Math.trunc(fee.cents / fee.by);
    case "waived":
      return 0;
  }
}

function unit$i(seed: number): number {
  const total = lineTotal$i(makeLine$i(seed));
  return (total + feeValue$i(pickFee$i(total))) % 1009;
}
""",
    "rust": """\
/// One priced line, unit $i.
struct Line$i {
    price: i64,
    qty: i64,
    rate: i64,
}

enum Fee$i {
    Flat(i64),
    Scaled(i64, i64),
    Waived,
}

fn make_line_$i(seed: i64) -> Line$i {
    Line$i { price: seed + $a, qty: seed / $b + $c, rate: $d }
}

fn line_total_$i(line: &Line$i) -> i64 {
    let gross = line.price * line.qty;
    let fee = gross * line.rate / 100;
    if fee > $e { gross + $e } else { gross + fee }
}

fn pick_fee_$i(total: i64) -> Fee$i {
    if total > $f {
        Fee$i::Scaled(total, $b)
    } else if total > $c {
        Fee$i::Flat($a)
    } else {
        Fee$i::Waived
    }
}

fn fee_value_$i(fee: &Fee$i) -> i64 {
    match fee {
        Fee$i::Flat(cents) => *cents,
        Fee$i::Scaled(cents, by) => cents / by,
        Fee$i::Waived => 0,
    }
}

fn unit_$i(seed: i64) -> i64 {
    let total = line_total_$i(&make_line_$i(seed));
    (total + fee_value_$i(&pick_fee_$i(total))) % 1009
}
""",
}

HEADER = {
    "tato": "",
    "python": "from dataclasses import dataclass\n\n\n",
    "typescript": "declare const console: { log(value: unknown): void };\n\n",
    "rust": "",
}

# How each language opens, steps and closes a function that threads `s` through a list of calls.
CHAIN = {
    "tato": ("fn {name}(s0: Int) -> Int {{", "  let s{n} = {call}(s{m});", "  s{n}\n}}"),
    "python": ("def {name}(s0: int) -> int:", "    s{n} = {call}(s{m})", "    return s{n}\n"),
    "typescript": ("function {name}(s0: number): number {{", "  const s{n} = {call}(s{m});", "  return s{n};\n}}"),
    "rust": ("fn {name}(s0: i64) -> i64 {{", "    let s{n} = {call}(s{m});", "    s{n}\n}}"),
}

MAIN = {
    "tato": "fn main() -> Unit uses {io} {\n  io.print(all_units(7))\n}\n",
    "python": 'if __name__ == "__main__":\n    print(all_units(7))\n',
    "typescript": "console.log(allUnits(7));\n",
    "rust": 'fn main() {\n    println!("{}", all_units(7));\n}\n',
}

NAMES = {
    "typescript": ("unit{}", "group{}", "allUnits"),
    None: ("unit_{}", "group_{}", "all_units"),
}


def constants(i: int) -> dict[str, int]:
    return {"i": i, "a": 11 + i % 89, "b": 2 + i % 7, "c": 3 + i % 13, "d": 1 + i % 17, "e": 40 + i % 61, "f": 500 + i % 401}


def chain(lang: str, name: str, calls: list[str]) -> str:
    opening, step, closing = CHAIN[lang]
    lines = [opening.format(name=name)]
    lines += [step.format(n=n, m=n - 1, call=call) for n, call in enumerate(calls, 1)]
    return "\n".join([*lines, closing.format(n=len(calls))])


def generate(lang: str, units: int) -> str:
    unit_name, group_name, all_name = NAMES.get(lang, NAMES[None])
    template = Template(UNIT[lang])
    gap = "\n\n" if lang == "python" else "\n"
    parts = [template.substitute(constants(i)) for i in range(units)]
    groups = []
    for g, start in enumerate(range(0, units, UNITS_PER_GROUP)):
        calls = [unit_name.format(i) for i in range(start, min(start + UNITS_PER_GROUP, units))]
        groups.append(group_name.format(g))
        parts.append(chain(lang, groups[-1], calls) + "\n")
    parts.append(chain(lang, all_name, groups) + "\n")
    parts.append(MAIN[lang])
    return HEADER[lang] + gap.join(parts)


def count_lines(source: str) -> int:
    """Non-blank lines, so a corpus cannot look faster by being airier."""
    return sum(1 for line in source.splitlines() if line.strip())
