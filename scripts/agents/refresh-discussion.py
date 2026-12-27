#!/usr/bin/env python3
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BACKLOG = os.path.join(ROOT, "docs", "feature-backlog.md")
DISCUSSION_71_NODE_ID = "D_kwDOToJS8M4Aou6G"

GROUPS = [
    ("开发中", "🟡", False),
    ("已认领", "📋", False),
    ("待集成", "⏳", False),
    ("就绪", "🟢", True),
    ("排队", "🧭", True),
    ("设计候选", "🧩", True),
    ("已完成", "✅", False),
    ("已取消", "⚪", True),
]
KNOWN_STATUSES = {status for status, _, _ in GROUPS}


def parse_rows(path=BACKLOG):
    rows = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            m = re.match(r"^\|\s*([A-F]-\d{2})\s*\|", line)
            if not m:
                continue
            cells = [c.strip() for c in line.split("|")[1:-1]]
            rid = cells[0]
            is_a = rid.startswith("A-")
            st_idx = 3 if is_a else 4
            who_idx = 4 if is_a else 5
            status = cells[st_idx] if len(cells) > st_idx else ""
            who = cells[who_idx] if len(cells) > who_idx else ""
            who = re.sub(r"@.*", "", who).strip() or "—"
            note = cells[-1] if len(cells) > st_idx + 1 else ""
            pm = re.search(r"PR #\d+[^；|]*", note)
            pr = pm.group(0).strip() if pm else ""
            rows.append(
                {
                    "id": rid,
                    "name": cells[1] if len(cells) > 1 else "",
                    "status": status,
                    "who": who,
                    "pr": pr,
                }
            )
    return rows


def build_body(rows):
    unknown = sorted(
        {row["status"] for row in rows if row["status"] not in KNOWN_STATUSES}
    )
    if unknown:
        raise ValueError(
            "未知任务状态: " + ", ".join(repr(status) for status in unknown)
        )
    out = ["> [功能清单](../../blob/dev/docs/feature-backlog.md)按状态汇总。", ""]
    for label, icon, compact in GROUPS:
        lst = [r for r in rows if r["status"] == label]
        if not lst:
            continue
        out.append("## " + icon + " " + label + "（" + str(len(lst)) + "）")
        if compact:
            out.append("| ID | 功能 | 备注 |")
            out.append("|---|---|---|")
            for r in lst:
                out.append(
                    "| " + r["id"] + " | " + r["name"] + " | " + (r["pr"] or "—") + " |"
                )
        else:
            out.append("| ID | 功能 | 认领者 | 备注 |")
            out.append("|---|---|---|---|")
            for r in lst:
                out.append(
                    "| "
                    + r["id"]
                    + " | "
                    + r["name"]
                    + " | "
                    + r["who"]
                    + " | "
                    + (r["pr"] or "—")
                    + " |"
                )
        out.append("")
    return "\n".join(out).rstrip() + "\n"


def update_discussion(body):
    query = (
        'mutation($b:String!){ updateDiscussion(input:{discussionId:"'
        + DISCUSSION_71_NODE_ID
        + '", body:$b}){ discussion { number url } } }'
    )
    payload = json.dumps({"query": query, "variables": {"b": body}})
    p = subprocess.run(
        ["gh", "api", "graphql", "--input", "-"],
        input=payload,
        capture_output=True,
        text=True,
    )
    if p.returncode != 0:
        raise SystemExit("gh 调用失败: " + p.stderr)
    print(p.stdout)


def main():
    rows = parse_rows()
    try:
        body = build_body(rows)
    except ValueError as err:
        raise SystemExit("Discussion 正文生成失败: " + str(err)) from err
    if "--update" in sys.argv:
        update_discussion(body)
        print("已刷新讨论（" + str(len(rows)) + " 行）")
    else:
        print(body)


if __name__ == "__main__":
    main()
