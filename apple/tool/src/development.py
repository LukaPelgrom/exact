"""Private macOS signing step embedded in exact (LLP 1242 D3)."""
import base64
import datetime
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import stat
import subprocess
import sys
import tempfile
from xml.parsers import expat

APP = "application-identifier"
TEAM = "com.apple.developer.team-identifier"
PREFIX = "$(AppIdentifierPrefix)"
LIMIT = 2 * 1024 * 1024


class Refusal(Exception):
    def __init__(self, field, fix=None):
        super().__init__(field)
        self.fix = fix or f"Check {field} for this development build."


def require(ok, field, fix=None):
    if not ok:
        raise Refusal(field, fix)


def run(field, program, *args, data=b""):
    try:
        result = subprocess.run(["/usr/bin/" + program, *args], input=data, capture_output=True)
    except OSError:
        raise Refusal(field)
    require(result.returncode == 0, field)
    return result.stdout


class UniqueKeys(dict):
    def __setitem__(self, key, value):
        require(key not in self, "profile plist")
        super().__setitem__(key, value)


def strings(items):
    return isinstance(items, list) and items and all(isinstance(s, str) and s for s in items)


def plist_doctype(name, system, public, internal):
    require(not internal and name == "plist" and public == "-//Apple//DTD PLIST 1.0//EN"
            and system == "http://www.apple.com/DTDs/PropertyList-1.0.dtd", "profile DTD")


def read_profile(path):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as f:
            require(stat.S_ISREG(os.fstat(fd).st_mode), "profile file")
            raw = f.read(LIMIT + 1)
    except OSError:
        raise Refusal("profile file")
    require(0 < len(raw) <= LIMIT, "profile size")
    content = run("profile CMS", "security", "cms", "-D", data=raw)
    try:
        if not content.startswith(b"bplist00"):
            parser = expat.ParserCreate()
            parser.StartDoctypeDeclHandler = plist_doctype
            parser.EntityDeclHandler = parser.SkippedEntityHandler = lambda *_: require(False, "profile entity")
            parser.Parse(content, True)
        profile = plistlib.loads(content, dict_type=UniqueKeys)
        require(isinstance(profile, dict), "profile plist")
    except Refusal:
        raise
    except Exception:
        raise Refusal("profile plist")
    return raw, profile


def permits(pattern, value):
    return pattern == value or (pattern.endswith(".*") and value.startswith(pattern[:-1]))


def grants(profile, required, device, now):
    platforms = profile.get("Platform")
    require(strings(platforms) and "iOS" in platforms, "Platform")
    start, end = profile.get("CreationDate"), profile.get("ExpirationDate")
    require(isinstance(start, datetime.datetime) and start <= now, "CreationDate")
    require(isinstance(end, datetime.datetime) and now < end, "ExpirationDate")
    require(profile.get("ProvisionsAllDevices", False) is False, "ProvisionsAllDevices")
    devices = profile.get("ProvisionedDevices")
    require(strings(devices) and (device is None or device.lower() in map(str.lower, devices)),
            "ProvisionedDevices")
    ids = {}
    for key in ("TeamIdentifier", "ApplicationIdentifierPrefix"):
        values = profile.get(key)
        require(strings(values) and len(values) == 1 and re.fullmatch("[A-Z0-9]{10}", values[0]), key)
        ids[key] = values[0]
    prefix = ids["ApplicationIdentifierPrefix"] + "."
    allowed = profile.get("Entitlements")
    require(isinstance(allowed, dict), "Entitlements")
    require(allowed.get("get-task-allow") is True, "Entitlements.get-task-allow")
    result = {}
    for key, value in required.items():
        field = "Entitlements." + key
        grant = allowed.get(key)
        if key == TEAM:
            value = ids["TeamIdentifier"]
            require(grant == value, field)
        elif key == APP:
            value = value.replace(PREFIX, prefix)
            require(isinstance(grant, str) and permits(grant, value), field)
        elif key == "aps-environment":
            require(value == grant == "development", field)
        elif key == "com.apple.developer.applesignin":
            require(value == grant == ["Default"], field,
                    "Enable Sign in with Apple for the App ID. Regenerate the development "
                    f'provisioning profile with {key} = ["Default"] and build again. '
                    "Use --unsigned if this build does not need to sign in.")
        elif key == "get-task-allow":
            require(value is True, field)
        elif key in ("keychain-access-groups", "com.apple.developer.associated-domains"):
            require(strings(value), field)
            if key == "keychain-access-groups":
                value = [v.replace(PREFIX, prefix) for v in value]
                require(strings(grant) and all(any(permits(p, v) for p in grant) for v in value), field)
            else:
                require(grant == "*" or strings(grant) and all("*" in grant or v in grant for v in value),
                        field, "Enable Associated Domains for the App ID and regenerate the development "
                        "profile to cover every domain in host.ios.associatedDomains.")
        else:
            raise Refusal(field)
        result[key] = value
    return result


def select(profile, identity, team, now):
    certs = profile.get("DeveloperCertificates")
    require(isinstance(certs, list) and all(isinstance(c, bytes) for c in certs), "DeveloperCertificates")
    listing = run("Keychain", "security", "find-identity", "-v", "-p", "codesigning")
    rows = re.findall(r'^\s*\d+\)\s+([A-Fa-f0-9]{40})\s+"([^"\n]+)"', listing.decode(), re.M)
    named = not re.fullmatch(r"[a-fA-F0-9]{40}|[a-fA-F0-9]{64}", identity)
    if not named:
        digest = hashlib.sha256 if len(identity) == 64 else hashlib.sha1
        pin = identity.lower()
    else:
        matches = [h for h, name in rows if name == identity]
        require(len(matches) == 1, "Keychain identity name")
        digest, pin = hashlib.sha1, matches[0].lower()
    matches = [c for c in certs if digest(c).hexdigest() == pin]
    require(len(matches) == 1, "DeveloperCertificates")
    leaf = matches[0]
    info = run("certificate", "openssl", "x509", "-inform", "der", "-noout", "-dates",
               "-subject", "-nameopt", "sep_multiline,esc_ctrl,utf8", data=leaf).decode()
    names = re.findall(r"^[ \t]*CN=(.*)$", info, re.M)
    require(len(names) == 1 and (not named or names == [identity])
            and names[0].startswith(("Apple Development: ", "iPhone Developer: ")),
            "certificate.CN")
    require(re.findall(r"^[ \t]*OU=(.*)$", info, re.M) == [team], "certificate.OU")
    for key in ("notBefore", "notAfter"):
        date = re.search("^" + key + "=(.*)$", info, re.M)
        require(date and (datetime.datetime.strptime(date[1], "%b %d %H:%M:%S %Y GMT") <= now)
                == (key == "notBefore"), "certificate." + key)
    selector = hashlib.sha1(leaf).hexdigest().upper()
    require(sum(h.upper() == selector for h, _ in rows) == 1, "Keychain identity")
    return leaf


def prepare(out, unsigned, profile, identity, required, device):
    try:
        target = Path(out).resolve()
        reserved = str(Path(unsigned).resolve()).casefold()
        require(not Path(out).is_symlink() and all(str(p).casefold() != reserved
                for p in [target, *target.parents]), "--out")
        if target.exists() and any(target.iterdir()):
            record = target / "product.json"
            require(record.is_file() and not record.is_symlink()
                    and json.loads(record.read_bytes()).get("signed") is True, "--out")
    except (OSError, ValueError, AttributeError, RuntimeError):
        raise Refusal("--out")
    raw, profile = read_profile(profile)
    now = datetime.datetime.utcnow()
    entitlements = grants(profile, required, device, now)
    leaf = select(profile, identity, entitlements[TEAM], now)
    return dict(profile=base64.b64encode(raw).decode(), leaf=base64.b64encode(leaf).decode(),
                entitlements=entitlements)


def sign(bundle, frameworks, snapshot):
    app = Path(bundle)
    profile = base64.b64decode(snapshot["profile"])
    leaf = base64.b64decode(snapshot["leaf"])
    selector = hashlib.sha1(leaf).hexdigest().upper()
    expected = snapshot["entitlements"]
    embedded = app / "embedded.mobileprovision"
    with embedded.open("xb") as f:
        f.write(profile)
    with tempfile.TemporaryDirectory(dir=app.parent) as work:
        plist = Path(work) / "signed.plist"
        plist.write_bytes(plistlib.dumps(expected))
        for code in [*(app / path for path in frameworks), app]:
            options = ["--entitlements", plist, "--generate-entitlement-der"] if code == app else []
            run("codesign", "codesign", "--sign", selector, "--timestamp=none", *options, code)
            run("signature", "codesign", "--verify", "--strict", code)
            prefix = work + "/leaf"
            run("certificate readback", "codesign", "-d", "--extract-certificates=" + prefix, code)
            cert = Path(prefix + "0")
            require(cert.is_file() and cert.read_bytes() == leaf, "certificate readback")
            cert.unlink()
            if code != app:
                grants = run("framework entitlements", "codesign", "-d", "--entitlements", "-", "--xml", code)
                require(not grants.strip(), "framework entitlements")
        actual = run("entitlements readback", "codesign", "-d", "--entitlements", "-", "--xml", app)
        try:
            require(plistlib.dumps(plistlib.loads(actual)) == plistlib.dumps(expected),
                    "entitlements readback")
        except (ValueError, plistlib.InvalidFileException, expat.ExpatError):
            raise Refusal("entitlements readback")
        require(embedded.is_file() and embedded.read_bytes() == profile, "embedded.mobileprovision")
    return True


def main():
    try:
        inputs = json.load(sys.stdin)
        answer = sign(**inputs) if "bundle" in inputs else prepare(**inputs)
    except Refusal as error:
        answer = dict(refused=error.fix)
    except Exception:
        answer = dict(refused="Check the signing files and Xcode tools.")
    json.dump(answer, sys.stdout)


if __name__ == "__main__":
    main()
