#!/usr/bin/env python3
"""Syntax checks for every deployment template, plus the registry against its JSON Schema.

    python3 deploy/tests/check_syntax.py

Needs PyYAML and jsonschema (pip install pyyaml jsonschema); tomllib is in the standard library.
CloudFormation short-form tags (!Ref, !Sub, ...) are accepted. Helm templates are Go templates,
not YAML, and are checked by `helm lint` in CI instead.
"""
import json
import pathlib
import subprocess
import sys
import tomllib
import xml.dom.minidom

import jsonschema
import yaml

ROOT = pathlib.Path(__file__).resolve().parents[2]


class CfnLoader(yaml.SafeLoader):
    pass


def _tag(loader, suffix, node):
    if isinstance(node, yaml.ScalarNode):
        return {suffix: loader.construct_scalar(node)}
    if isinstance(node, yaml.SequenceNode):
        return {suffix: loader.construct_sequence(node)}
    return {suffix: loader.construct_mapping(node)}


CfnLoader.add_multi_constructor("!", _tag)

failures = []
checked = 0


def check(path, fn):
    global checked
    try:
        fn(path)
        checked += 1
    except Exception as exc:  # noqa: BLE001 - report every failure
        failures.append(f"{path.relative_to(ROOT)}: {exc}")


def yaml_all(path):
    list(yaml.safe_load_all(path.read_text()))


def cfn(path):
    doc = yaml.load(path.read_text(), Loader=CfnLoader)
    assert doc["AWSTemplateFormatVersion"] == "2010-09-09"
    assert doc["Resources"], "no resources"


def cloud_init(path):
    text = path.read_text()
    assert text.startswith("#cloud-config\n"), "first line must be #cloud-config"
    doc = yaml.safe_load(text)
    compose = yaml.safe_load(doc["write_files"][0]["content"])
    assert set(compose["services"]) == {"ax", "caddy"}, "embedded Compose bundle"


registry = json.loads((ROOT / "deploy/registry/registry.json").read_text())
schema = json.loads((ROOT / "deploy/registry/registry.schema.json").read_text())
jsonschema.Draft202012Validator.check_schema(schema)
for err in jsonschema.Draft202012Validator(schema).iter_errors(registry):
    failures.append(f"registry.json {list(err.path)}: {err.message}")

templates = sorted({f for p in registry["platforms"] for t in p["templates"]
                    for f in ([ROOT / t] if (ROOT / t).is_file() else (ROOT / t).rglob("*")) if f.is_file()})
for path in templates:
    rel = str(path.relative_to(ROOT))
    name = path.name
    if "/helm/ax-mcp/templates/" in rel or name == ".helmignore":
        continue
    if rel.startswith("deploy/aws/") and name.endswith(".yaml"):
        check(path, cfn)
    elif rel == "deploy/cloud-init/ax-mcp.yaml":
        check(path, cloud_init)
    elif name.endswith((".yaml", ".yml")):
        check(path, yaml_all)
    elif name.endswith(".json"):
        check(path, lambda p: json.loads(p.read_text()))
    elif name.endswith(".toml"):
        check(path, lambda p: tomllib.loads(p.read_text()))
    elif name.endswith(".xml"):
        check(path, lambda p: xml.dom.minidom.parse(str(p)))
    elif name.endswith(".sh") or name == "ax-serve-repo.sh":
        check(path, lambda p: subprocess.run(["sh", "-n", str(p)], check=True))

# The cloud-init and CloudFormation sources are templates; their outputs are checked above.
check(ROOT / "deploy/helm/ax-mcp/values.schema.json",
      lambda p: jsonschema.Draft7Validator.check_schema(json.loads(p.read_text())))
check(ROOT / "deploy/helm/ax-mcp/values.yaml", yaml_all)

if failures:
    print(f"check_syntax: {len(failures)} problem(s)")
    for f in failures:
        print(f"  - {f}")
    sys.exit(1)
print(f"check_syntax: registry schema and {checked} template files OK")
