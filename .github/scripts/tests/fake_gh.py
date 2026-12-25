"""Stands in for `gh`: answers from the JSON file in FAKE_GH_STATE and records each call there."""

import hashlib
import json
import os
import pathlib
import subprocess
import sys

STATE = pathlib.Path(os.environ["FAKE_GH_STATE"])


def stop(text):
    print(f"fake gh: {text}", file=sys.stderr)
    sys.exit(1)


def option(args, name, default=None):
    return args[args.index(name) + 1] if name in args else default


def show(value, query):
    text = json.dumps(value)
    if query is None:
        print(text)
    else:
        sys.exit(subprocess.run(["jq", "-r", query], input=text, text=True).returncode)


def main(args):
    state = json.loads(STATE.read_text())
    state["calls"].append(args)
    STATE.write_text(json.dumps(state))

    if args[0] == "api":
        path = next(a for a in args[1:] if a.startswith("repos/"))
        path = path.removeprefix("repos/o/r/").split("?")[0]
        if path in state["errors"]:
            stop(f"HTTP 500 for {path}")
        if option(args, "--method") == "PATCH":
            release = next(r for r in state["releases"] if f"releases/{r['id']}" == path)
            release.update(draft=False, immutable=True)
            STATE.write_text(json.dumps(state))
            answer = release
        elif path == "releases":
            answer = state["releases"]
        elif path.startswith("releases/") and path.endswith("/assets"):
            answer = state["assets"]
        elif path.startswith("git/matching-refs/tags/"):
            prefix = "refs/tags/" + path.removeprefix("git/matching-refs/tags/")
            answer = [{"ref": t} for t in state["tags"] if t.startswith(prefix)]
        elif path in state["answers"]:
            answer = state["answers"][path]
        else:
            stop(f"HTTP 404 for {path}")
        show(answer, option(args, "--jq"))
    elif args[:2] == ["release", "download"]:
        files = state["downloads"].get(args[2]) or stop(f"no release {args[2]}")
        for name, content in files.items():
            (pathlib.Path(option(args, "--dir")) / name).write_text(content)
    elif args[:2] == ["release", "create"]:
        tag = args[2]
        for file in args[3 : args.index("--repo")]:
            data = pathlib.Path(file).read_bytes()
            state["assets"].append(
                {
                    "name": os.path.basename(file),
                    "size": len(data),
                    "state": "uploaded",
                    "digest": state["digest"] or "sha256:" + hashlib.sha256(data).hexdigest(),
                }
            )
        state["releases"].append({"id": 7, "tag_name": tag, "draft": True, "html_url": "https://x/7"})
        state["tags"].append(f"refs/tags/{tag}")
        state["answers"][f"git/ref/tags/{tag}"] = {"object": {"sha": option(args, "--target")}}
        STATE.write_text(json.dumps(state))
    else:
        stop(f"unexpected call {args}")


main(sys.argv[1:])
