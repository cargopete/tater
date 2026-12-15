/** `newline` is the line break that closes this value, or empty when printing on one line. */
function show(json: Json, newline: string): string {
  const inner = newline && newline + "  ";
  const wrap = (open: string, parts: string[], close: string) =>
    parts.length === 0 ? open + close : open + inner + parts.join("," + inner) + newline + close;
  switch (json.kind) {
    case "Null":
      return "null";
    case "Flag":
    case "Number":
      return String(json.value);
    case "Str":
      return `"${json.value}"`;
    case "Arr":
      return wrap("[", json.items.map((item) => show(item, inner)), "]");
    case "Obj": {
      const colon = newline ? ": " : ":";
      return wrap("{", json.fields.map((f) => `"${f.key}"${colon}${show(f.value, inner)}`), "}");
    }
  }
}

export function compact(json: Json): string {
  return show(json, "");
}

export function pretty(json: Json): string {
  return show(json, "\n");
}
