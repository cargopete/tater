"""Answers the externs of orders.tato: one JSON request per line in, one JSON reply per line out."""
import json
import sys

ORDERS = {
    1001: {"id": 1001, "customer": "ada", "cents": 4200},
    1002: {"id": 1002, "customer": "grace", "cents": 1350},
}


def fetch_order(id):
    return ORDERS[id]


FNS = {"fetch_order": fetch_order}

for line in sys.stdin:
    call = json.loads(line)
    try:
        reply = {"id": call["id"], "ok": FNS[call["fn"]](**call["args"])}
    except Exception as e:
        reply = {"id": call["id"], "err": f"{type(e).__name__}: {e}"}
    print(json.dumps(reply), flush=True)
