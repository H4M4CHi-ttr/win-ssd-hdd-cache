"""Read-only, point-in-time PnP model check. No device identifiers in reports."""
import argparse
import ctypes
import json
import os
import re
from pathlib import Path
import subprocess
import sys
from xml.etree import ElementTree as ET


class Hold(Exception):
    """Static diagnostic only: never include PnP output, input or command arguments."""


def identifier(text):
    # An ambiguous conversion of an identifier cannot serve as a witness.
    if not text or not text.isascii() or not text.isprintable() or "?" in text:
        raise Hold("unreadable_identifier")
    return text.upper()


def device_rows(root):
    if root.tag != "PnpUtil":
        raise Hold("unexpected_xml")
    rows = {}
    for node in root:
        if node.tag != "Device":
            raise Hold("unexpected_xml")
        key = identifier(node.get("InstanceId"))
        if key in rows:
            raise Hold("duplicate_instance")
        rows[key] = node
    return rows


def ids(node, group, item):
    groups = node.findall(group)
    if len(groups) != 1 or not len(groups[0]) or any(x.tag != item for x in groups[0]):
        raise Hold("incomplete_id_arrays")
    return tuple(identifier(x.text) for x in groups[0])


def read_snapshot(query):
    roster = {}
    for key, node in device_rows(query("/class", "DiskDrive", "/deviceids")).items():
        roster[key] = (ids(node, "HardwareIds", "HardwareId"), ids(node, "CompatibleIds", "CompatibleId"))
    connected = set(device_rows(query("/class", "DiskDrive", "/connected")))
    if not connected or not connected.issubset(roster):
        raise Hold("incomplete_disk_inventory")
    return roster, connected


def examine(snapshot, native_matches, target):
    before = snapshot()
    roster, connected = before
    if target is not None and target not in connected:
        raise Hold("target_not_connected")
    selected = connected if target is None else {target}
    witnessed = 0
    for key in selected:
        other_ids = {value for other, groups in roster.items() if other != key
                     for group in groups for value in group}
        # Use only a literal, enumerator-qualified hardware ID from the disk itself.
        for candidate in roster[key][0]:
            if ("\\" not in candidate or candidate in other_ids
                    or any(ch in candidate for ch in '*?%,;"[]=')):
                continue
            matches = native_matches(candidate)
            if key not in matches:
                raise Hold("inconsistent_native_match")
            if matches == {key}:
                witnessed += 1
                break
    if before != snapshot():
        raise Hold("disk_inventory_changed")
    return len(roster), len(connected), len(selected), witnessed


def system_query():
    if os.name != "nt":
        raise Hold("windows_required")
    if ctypes.windll.shell32.IsUserAnAdmin():
        raise Hold("use_a_standard_user_process")
    buf = ctypes.create_unicode_buffer(32768)
    n = ctypes.windll.kernel32.GetSystemDirectoryW(buf, len(buf))
    if not 0 < n < len(buf):
        raise Hold("system_directory_unavailable")
    exe = Path(buf.value) / "pnputil.exe"
    oem = "cp" + str(ctypes.windll.kernel32.GetOEMCP())

    def query(*filters):
        proc = subprocess.run([str(exe), "/enum-devices", *filters, "/format", "xml"],
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        if proc.returncode:
            raise Hold("pnputil_query_failed")
        try:
            return ET.fromstring(proc.stdout)
        except (ET.ParseError, ValueError):
            # Some Windows builds declare UTF-8 but redirect descriptions in the OEM code page.
            return ET.fromstring(proc.stdout.decode(oem))
    return query


def private_target(stream):
    if stream.isatty():
        raise Hold("private_stdin_required")
    first = stream.readline()
    if stream.read(1):
        raise Hold("expected_one_instance")
    return identifier(first.removesuffix("\n").removesuffix("\r"))


def private_binding(stream):
    """One private lab binding: target instance, literal model, OS instance."""
    if stream.isatty():
        raise Hold("private_stdin_required")
    fields = []
    for _ in range(3):
        line = stream.readline(202)
        value = identifier(line.removesuffix("\n").removesuffix("\r"))
        if len(value) >= 200 or value.strip() != value:
            raise Hold("invalid_binding")
        fields.append(value)
    if stream.read(1) or not re.fullmatch(r"[A-Z0-9_]+\\[A-Z0-9_&.+-]+", fields[1]):
        raise Hold("invalid_binding")
    return tuple(fields)


def examine_bound(snapshot, native_matches, target, model, system):
    # A different hardware ID that happens to be unique is irrelevant to this INF.
    before = snapshot()
    roster, connected = before
    if target == system or not {target, system}.issubset(connected):
        raise Hold("target_or_os_not_distinct_and_connected")
    if model not in roster[target][0]:
        raise Hold("model_not_target_hardware_id")
    if any(model in group for key, groups in roster.items() if key != target for group in groups):
        return False
    first = native_matches(model)
    if target not in first:
        raise Hold("inconsistent_native_match")
    if before != snapshot():
        raise Hold("disk_inventory_changed")
    if native_matches(model) != first:
        raise Hold("all_class_matches_changed")
    return first == {target}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    args = parser.add_mutually_exclusive_group(required=True)
    args.add_argument("--survey", action="store_true", help="aggregate all connected disk nodes")
    args.add_argument("--bound-stdin", action="store_true",
                      help="three private lines: target instance, literal lab model, OS instance")
    args.add_argument("--target-stdin", action="store_true", help="read one independently verified instance ID from private stdin")
    options = parser.parse_args()
    try:
        query = system_query()
        if options.bound_stdin:
            exclusive = examine_bound(
                lambda: read_snapshot(query),
                lambda candidate: set(device_rows(query("/deviceid", candidate))),
                *private_binding(sys.stdin),
            )
            print(json.dumps({"result": "only_bound_target_observed" if exclusive else "additional_match",
                              "os_role_verified": False, "registration_authorized": False}))
            return 0 if exclusive else 2
        target = private_target(sys.stdin) if options.target_stdin else None
        total, connected, selected, witnessed = examine(
            lambda: read_snapshot(query),
            lambda candidate: set(device_rows(query("/deviceid", candidate))),
            target,
        )
    except (Hold, OSError, subprocess.SubprocessError, ET.ParseError, ValueError) as exc:
        print(json.dumps({"result": "inconclusive", "reason": str(exc) if isinstance(exc, Hold) else "query_or_xml_error"}))
        return 2
    print(json.dumps({"result": "observed", "registered_disks": total, "connected_disks": connected,
                      "examined_disks": selected, "with_singleton_hardware_id": witnessed,
                      "without_observed_witness": selected - witnessed, "registration_authorized": False}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
