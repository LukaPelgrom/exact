"""Exercise the installed macOS tools without changing trust settings."""
import datetime
from functools import partial
import hashlib
import importlib.util
import json
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

source = Path(__file__).resolve().parents[3] / "apple/tool/src/development.py"
spec = importlib.util.spec_from_file_location("development", source)
dev = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dev)

TEAM = "ABC1234567"
PREFIX = "OLD1234567"
NAME = "Apple Development: José Test (ABC1234567)"
PHONE = "TEST-PHONE"
ID = "org.example.test"
DOMAIN = "com.apple.developer.associated-domains"
SIGN_IN = "com.apple.developer.applesignin"
GROUPS = "keychain-access-groups"
TASK = "get-task-allow"
REQUIRED = {dev.APP: dev.PREFIX + ID, dev.TEAM: "$(TeamIdentifier)", TASK: True,
            GROUPS: [dev.PREFIX + ID], DOMAIN: ["applinks:example.org"], SIGN_IN: ["Default"]}


def tool(name, *args, data=b""):
    return subprocess.run(["/usr/bin/" + name, *args], input=data, capture_output=True,
                          check=True).stdout


def private_tools(chain, field, program, *args, run=dev.run, **kw):
    if field == "Keychain":
        args = ("find-identity", "-p", "codesigning", chain)
    if field == "codesign":
        args = ("--keychain", chain, *args)
    return run(field, program, *args, **kw)


def files(path):
    return {p: p.read_bytes() for p in path.rglob("*") if p.is_file()}


def compile_ios(binary, *options):
    tool("xcrun", "--sdk", "iphoneos", "clang", "-x", "c", "-arch", "arm64",
         "-miphoneos-version-min=17", "-Wl,-no_adhoc_codesign", *options, "-", "-o", binary,
         data=b"int main(void) {return 0;}")


class Identity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        root = cls.root = Path(tmp.name)
        chain = cls.chain = root / "test.keychain-db"
        key, cert = root / "key", root / "cert"
        config = root / "test.cnf"
        config.write_text(f"""[req]
distinguished_name = dn
prompt = no
x509_extensions = ext
[dn]
CN = {NAME}
OU = {TEAM}
O = Café Test
[ext]
keyUsage = digitalSignature
extendedKeyUsage = codeSigning
""")
        tool("openssl", "req", "-new", "-nodes", "-newkey", "rsa:2048", "-days", "1",
             "-utf8", "-x509", "-keyout", key, "-out", cert, "-config", config)
        leaf = tool("openssl", "x509", "-in", cert, "-outform", "der")
        cls.pin = hashlib.sha256(leaf).hexdigest()
        cls.sha1 = hashlib.sha1(leaf).hexdigest()
        p12 = root / "key.p12"
        tool("openssl", "pkcs12", "-export", "-keypbe", "PBE-SHA1-3DES", "-certpbe",
             "PBE-SHA1-3DES", "-macalg", "sha1", "-inkey", key, "-in", cert,
             "-out", p12, "-passout", "pass:test")
        tool("security", "create-keychain", "-p", "test", chain)
        cls.addClassCleanup(tool, "security", "delete-keychain", chain)
        tool("security", "unlock-keychain", "-p", "test", chain)
        tool("security", "import", p12, "-k", chain, "-P", "test", "-T", "/usr/bin/codesign")
        tool("security", "set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", "test", chain)
        cls.now = datetime.datetime.utcnow().replace(microsecond=0)
        cls.profile = {
            "AppIDName": "Test", "ApplicationIdentifierPrefix": [PREFIX],
            "CreationDate": cls.now - datetime.timedelta(hours=1),
            "Platform": ["iOS", "xrOS", "visionOS"], "IsXcodeManaged": False,
            "DeveloperCertificates": [leaf], "DER-Encoded-Profile": b"synthetic",
            "Entitlements": {
                dev.APP: PREFIX + ".org.example.*", GROUPS: [PREFIX + ".*", "com.apple.token"],
                TASK: True, dev.TEAM: TEAM, DOMAIN: "*", "aps-environment": "development",
                SIGN_IN: ["Default"],
            },
            "ExpirationDate": cls.now + datetime.timedelta(days=2),
            "Name": "Test", "ProvisionedDevices": [PHONE], "TeamIdentifier": [TEAM],
            "TeamName": "Café Test", "TimeToLive": 2,
            "UUID": "00000000-0000-0000-0000-000000000001", "Version": 1,
        }
        cls.path = root / "private.mobileprovision"
        cls.path.write_bytes(cls.cms(plistlib.dumps(cls.profile, sort_keys=False)))

    @classmethod
    def cms(cls, data):
        return tool("openssl", "cms", "-sign", "-binary", "-nodetach", "-outform", "der",
                    "-inkey", cls.root / "key", "-signer", cls.root / "cert", data=data)


class Publication(Identity):
    def test_publish(self):
        manifest = json.loads(input())
        host = manifest["hosts"][0]
        pack = self.root / "pack"
        template = pack / host["bundle_dir"]
        template.mkdir(parents=True)
        binary = template / host["executable_name"]
        compile_ios(binary)
        host.update(executable_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                    host_bytes=binary.stat().st_size)
        (pack / "apple/manifest.json").write_text(json.dumps(manifest))
        (self.root / "app.contract").write_text('component Test\n  view\n    text "Test"\n')
        (self.root / "app.json").write_text(json.dumps({"app": {"name": "Test", "id": ID}}))
        ios = self.root / ".exact/build/ios"
        signed, unsigned = ios / "device-signed", ios / "device"

        def check_private(data):
            for secret in (NAME, PHONE, self.pin, self.sha1, str(self.path)):
                self.assertFalse(secret.encode() in data)

        def build(*args):
            command = ["build", "ios", "--sdk", "device", "--host-pack", str(pack), "--json", *args]
            print(json.dumps([str(self.root), command]), flush=True)
            reply = input()
            check_private(reply.encode())
            return json.loads(reply)

        pair = ["--sign-identity", self.pin, "--provisioning-profile", str(self.path), "--device", PHONE]
        self.assertEqual(build("--unsigned")["verdict"], "pass")
        before = files(unsigned)
        signed.mkdir()
        signed.chmod(0o755)
        result = build(*pair)
        self.assertEqual(result["findings"], [])
        self.assertEqual(result["verdict"], "pass")
        self.assertEqual(signed.stat().st_mode & 0o777, 0o700)
        for path in signed.glob("*.json"):
            check_private(path.read_bytes())
        product = json.loads((signed / "product.json").read_bytes())
        bundle = signed / "Test.app"
        for record in (product, result["result"]):
            self.assertIs(record["signed"], True)
            self.assertIs(record["distributable"], False)
            self.assertEqual(Path(record["bundle"]), bundle)
        self.assertEqual(product["identifier"], ID)
        tool("codesign", "--verify", "--strict", bundle)
        tool("codesign", "-d", "--extract-certificates=" + str(self.root / "leaf"), bundle)
        self.assertEqual((self.root / "leaf0").read_bytes(), self.profile["DeveloperCertificates"][0])
        grants = tool("codesign", "-d", "--entitlements", "-", "--xml", bundle)
        self.assertEqual(plistlib.loads(grants), {dev.APP: PREFIX + "." + ID, dev.TEAM: TEAM, TASK: True})
        self.assertTrue((bundle / "embedded.mobileprovision").read_bytes() == self.path.read_bytes())
        prior = files(signed)
        for args, field in [([*pair, "--bundle-id", "com.example.other"], dev.APP),
                            (["--unsigned", "--out", str(signed)], "separate --out")]:
            refusal = build(*args)
            self.assertIn(field, refusal["findings"][0]["message"])
            self.assertTrue(files(signed) == prior)
        script = template / "image.png"
        script.write_bytes(b"#!/bin/sh")
        message = build(*pair)["findings"][0]["message"]
        self.assertIn("stamp.signed-template-refused", message)
        self.assertIn(f"Remove `{script}`", message)
        self.assertTrue(files(signed) == prior)
        self.assertTrue(files(unsigned) == before)
        assets = self.root / "assets"
        assets.mkdir()
        script.rename(assets / script.name)
        self.assertIn("bundle: supply only unsigned", build(*pair)["findings"][0]["message"])
        self.assertTrue(files(signed) == prior)
        self.assertTrue(files(unsigned) == before)
        self.assertFalse(list(ios.glob(".exact-ios-stage-*")))


class Signing(Identity):
    def test_cli(self):
        unsigned = self.root / "external"
        signed = app_dir / ".exact/build/ios/device-signed"
        signed.mkdir(parents=True)
        (signed / "product.json").write_text('{"signed":true}')
        (signed / "old").write_bytes(b"old output")

        def build(*args):
            result = subprocess.run([exact, "build", "ios", "--sdk", "device", "--host-pack", pack,
                                     "--json", *args], cwd=app_dir, capture_output=True)
            for secret in (NAME, PHONE, self.pin, str(self.path)):
                self.assertFalse(secret.encode() in result.stdout + result.stderr)
            return json.loads(result.stdout)

        self.assertEqual(build("--unsigned", "--out", unsigned)["verdict"], "pass")
        prior = files(unsigned), files(signed)
        pair = ["--device", PHONE, "--sign-identity", self.pin, "--provisioning-profile", self.path]
        for args, field in [([], dev.APP), (["--bundle-id", ID], "Keychain identity"),
                            (["--out", unsigned], "--out"), (["--out", signed.parent / "device"], "--out")]:
            result = build(*pair, *args)
            self.assertEqual(result["exit_code"], 3)
            self.assertIn(field, result["findings"][0]["message"])
            self.assertEqual(prior, (files(unsigned), files(signed)))
            self.assertFalse(list(signed.parent.glob(".exact-ios-stage-*")))

        module = app_dir / "modules/probe"
        (module / "ios").mkdir(parents=True)
        (module / "ios/Probe.swift").write_text("// provider")
        (module / "module.contract").write_text("module:\n  requires signin.apple\n  async read() -> string\n")
        (app_dir / "app.json").write_text(json.dumps({
            "app": {"name": "Test", "id": ID}, "grants": ["signin.apple"], "packages": ["local/probe"]
        }))
        (app_dir / "app.contract").write_text("""use read from "local/probe"
component App:
  mutation answer as shape string
  action start:
    send answer = read()
  view:
    button "Read" press=start
""")
        grants = self.profile["Entitlements"].copy()
        del grants[SIGN_IN]
        missing = self.root / "missing.mobileprovision"
        missing.write_bytes(self.cms(plistlib.dumps(dict(self.profile, Entitlements=grants))))
        finding = build("--sign-identity", self.pin, "--provisioning-profile", missing)["findings"][0]
        self.assertIn("Enable Sign in with Apple for the App ID. Regenerate the development "
                      f'provisioning profile with {SIGN_IN} = ["Default"] and build again. '
                      "Use --unsigned if this build does not need to sign in.", finding["message"])
        self.assertEqual(finding["fixes"][0]["action"]["argv"], ["exact", "build", "ios", "--unsigned"])
        self.assertEqual(prior, (files(unsigned), files(signed)))

    def test_snapshot(self):
        self.assertTrue(dev.read_profile(self.path) == (self.path.read_bytes(), self.profile))
        binary = self.root / "binary"
        binary.write_bytes(self.cms(plistlib.dumps(self.profile, fmt=plistlib.FMT_BINARY)))
        self.assertTrue(dev.read_profile(binary) == (binary.read_bytes(), self.profile))
        link = self.root / "link"
        link.symlink_to(self.path)
        for path in [link, self.root, self.root / "missing"]:
            with self.assertRaisesRegex(dev.Refusal, "profile file"):
                dev.read_profile(path)
        bad = self.root / "invalid"
        for data, field in [(b"x" * (dev.LIMIT + 1), "size"), (b"broken", "CMS"),
                            (self.cms(b"invalid"), "plist")]:
            bad.write_bytes(data)
            with self.assertRaisesRegex(dev.Refusal, field):
                dev.read_profile(bad)
        xml = plistlib.dumps(self.profile)
        declaration = xml.splitlines()[1]
        self.assertTrue(declaration.startswith(b"<!DOCTYPE plist PUBLIC "))
        plain = self.root / "plain"
        plain.write_bytes(self.cms(xml.replace(declaration, b"")))
        self.assertTrue(dev.read_profile(plain) == (plain.read_bytes(), self.profile))
        for replacement in [
            declaration[:-1] + b" []>",
            declaration[:-1] + b' [<!ENTITY x "value">]>',
            declaration[:-1] + b' [<!ENTITY x SYSTEM "file:///missing">]>',
            declaration.replace(b"Apple", b"Other"),
            declaration.replace(b"www.apple.com", b"example.org"),
            declaration.replace(b"plist PUBLIC", b"other PUBLIC"),
        ]:
            bad.write_bytes(self.cms(xml.replace(declaration, replacement)))
            with self.assertRaisesRegex(dev.Refusal, "profile DTD"):
                dev.read_profile(bad)
        bad.write_bytes(self.cms(xml.replace(b"Test</string>", b"&missing;</string>")))
        with self.assertRaisesRegex(dev.Refusal, "profile entity"):
            dev.read_profile(bad)

    def test_admission(self):
        for key, value in [
            ("Platform", ["macOS"]), ("Platform", "iOS"), ("CreationDate", self.now + datetime.timedelta(1)),
            ("ExpirationDate", self.now), ("ProvisionedDevices", None), ("ProvisionedDevices", []),
            ("ProvisionedDevices", ["OTHER"]), ("ProvisionsAllDevices", True),
            ("ApplicationIdentifierPrefix", []), ("TeamIdentifier", [TEAM, PREFIX]),
        ]:
            with self.assertRaisesRegex(dev.Refusal, key):
                dev.grants({**self.profile, key: value}, REQUIRED, PHONE, self.now)
        for key, value in [(TASK, False), (TASK, 1), (dev.TEAM, PREFIX), (dev.APP, TEAM + ".*"),
                           (dev.APP, PREFIX + ".org.other.*"), (dev.APP, "*"),
                           (GROUPS, [TEAM + ".*"]), (GROUPS, "*"), (DOMAIN, ["example.org"]),
                           (DOMAIN, {"unknown": True}), (DOMAIN, ["*", 1]),
                           (SIGN_IN, "Default"), (SIGN_IN, ["*"]), (SIGN_IN, [])]:
            for replacement in [{key: value}, {}]:
                allowed = self.profile["Entitlements"].copy()
                del allowed[key]
                with self.assertRaisesRegex(dev.Refusal, key):
                    dev.grants(dict(self.profile, Entitlements={**allowed, **replacement}),
                               REQUIRED, None, self.now)
        push = "aps-environment"
        required = {**REQUIRED, push: "development"}
        self.assertEqual(dev.grants(self.profile, required, None, self.now)[push], "development")
        for requested, granted in [("development", "production"), ("development", None),
                                   ("production", "production")]:
            allowed = {**self.profile["Entitlements"], push: granted}
            with self.assertRaisesRegex(dev.Refusal, push):
                dev.grants(dict(self.profile, Entitlements=allowed),
                           {**REQUIRED, push: requested}, None, self.now)

    def test_leaf(self):
        # Only the test admits a self-signed leaf from this private keychain.
        listing = tool("security", "find-identity", "-p", "codesigning", self.chain)
        original = dev.run
        with patch.object(dev, "run", lambda field, *a, **kw:
                          listing if field == "Keychain" else original(field, *a, **kw)):
            for identity in [self.sha1, self.pin.upper(), NAME]:
                self.assertEqual(dev.select(self.profile, identity, TEAM, self.now),
                                 self.profile["DeveloperCertificates"][0])
            for identity, team, offset, field in [
                ("0" * 40, TEAM, 0, "DeveloperCertificates"), (NAME[:-1], TEAM, 0, "name"),
                (self.pin, PREFIX, 0, "OU"), (self.pin, TEAM, -1, "notBefore"),
                (self.pin, TEAM, 2, "notAfter")
            ]:
                with self.assertRaisesRegex(dev.Refusal, field):
                    dev.select(self.profile, identity, team, self.now + datetime.timedelta(days=offset))
            with self.assertRaisesRegex(dev.Refusal, "DeveloperCertificates"):
                dev.select(dict(self.profile, DeveloperCertificates=self.profile["DeveloperCertificates"] * 2),
                           self.pin, TEAM, self.now)

        def distribution(field, *args, **kw):
            if field == "Keychain":
                return listing
            return original(field, *args, **kw).replace(b"Apple Development:", b"Apple Distribution:")

        with patch.object(dev, "run", distribution), self.assertRaisesRegex(dev.Refusal, "certificate.CN"):
            dev.select(self.profile, self.pin, TEAM, self.now)
        for identities, name, field in [(listing * 2, NAME, "name"), (b"", self.pin, "Keychain identity")]:
            with patch.object(dev, "run", lambda key, *a, **kw:
                              identities if key == "Keychain" else original(key, *a, **kw)):
                with self.assertRaisesRegex(dev.Refusal, field):
                    dev.select(self.profile, name, TEAM, self.now)

    def test_inside_out(self):
        order = []
        mutation = None

        def local(field, program, *args, **kw):
            self.assertNotIn("--deep", args)
            if field == "codesign":
                if mutation == field and args[-1] == app:
                    raise dev.Refusal(field)
                order.append(args[-1].name)
            data = private_tools(self.chain, field, program, *args, **kw)
            if field == mutation == "framework entitlements":
                return plistlib.dumps({TASK: True})
            if field == mutation == "certificate readback":
                Path(args[1].split("=")[1] + "0").write_bytes(b"wrong")
            if field == "entitlements readback":
                if mutation == field:
                    return plistlib.dumps({})
                if mutation == "embedded.mobileprovision":
                    (app / mutation).write_bytes(b"wrong")
            return data

        with patch.object(dev, "run", local):
            snapshot = dev.prepare(self.root / "new", self.root / "unsigned", self.path,
                                   self.pin, REQUIRED, PHONE.lower())
            self.assertEqual(snapshot["entitlements"], {**REQUIRED, dev.APP: PREFIX + "." + ID,
                             dev.TEAM: TEAM, GROUPS: [PREFIX + "." + ID]})
            template = self.root / "Test.app"
            framework = template / "Frameworks/Kit.framework"
            framework.mkdir(parents=True)
            for bundle, kind, options in [(template, "APPL", []), (framework, "FMWK", ["-dynamiclib"])]:
                info = dict(CFBundleIdentifier=ID, CFBundleExecutable=bundle.stem,
                            CFBundlePackageType=kind, CFBundleVersion="1")
                (bundle / "Info.plist").write_bytes(plistlib.dumps(info))
                compile_ios(bundle / bundle.stem, *options)
            paths = [framework.relative_to(template)]
            for mutation in [None, "codesign", "framework entitlements", "certificate readback",
                             "entitlements readback", "embedded.mobileprovision"]:
                with tempfile.TemporaryDirectory(dir=self.root) as stage:
                    app = shutil.copytree(template, Path(stage) / "Test.app")
                    order.clear()
                    if mutation:
                        with self.assertRaisesRegex(dev.Refusal, mutation):
                            dev.sign(app, paths, snapshot)
                    else:
                        dev.sign(app, paths, snapshot)
                        self.assertEqual(order, ["Kit.framework", "Test.app"])
                        self.assertEqual((app / "embedded.mobileprovision").read_bytes(), self.path.read_bytes())


class Domains(Identity):
    @classmethod
    def setUpClass(cls):
        super().setUpClass()
        cls.binary = cls.root / "device"
        compile_ios(cls.binary)

    def make_app(self, parent):
        app = parent / "Test.app"
        app.mkdir(parents=True)
        info = dict(CFBundleIdentifier=ID, CFBundleExecutable="Test", CFBundlePackageType="APPL")
        (app / "Info.plist").write_bytes(plistlib.dumps(info))
        shutil.copy2(self.binary, app / "Test")
        return app

    def assert_signed(self, app, expected):
        tool("codesign", "--verify", "--strict", app)
        read = partial(tool, "codesign", "-d", "--entitlements", "-")
        self.assertEqual(plistlib.loads(read("--xml", app)), expected)
        der = read("--der", app)
        self.assertEqual(plistlib.loads(tool("derq", "query", "--xml", data=der)), expected)

    def test_simulator(self):
        expected = {DOMAIN: domains}
        self.assertEqual(plistlib.loads(inputs["simulator"].encode()), expected)
        binary = self.root / "simulator"
        tool("xcrun", "--sdk", "iphonesimulator", "clang", "-x", "c", "-arch", "arm64",
             "-mios-simulator-version-min=17", *inputs["link"], "-", "-o", binary,
             data=b"int main(void) {return 0;}")
        tool("codesign", "--force", "--sign", "-", binary)
        self.assertFalse(tool("codesign", "-d", "--entitlements", "-", "--xml", binary))
        headers = tool("xcrun", "otool", "-l", binary).decode()
        image = binary.read_bytes()
        for name in ("__entitlements", "__ents_der"):
            section = re.search(rf"sectname {name}\s+segname __TEXT\s+addr \S+\s+size (\S+)\s+offset (\d+)", headers)
            self.assertIsNotNone(section, name)
            size, offset = (int(value, 0) for value in section.groups())
            data = image[offset:offset + size]
            if name == "__ents_der":
                data = tool("derq", "query", "--xml", data=data)
            self.assertEqual(plistlib.loads(data), expected)

    def test_device(self):
        app = self.make_app(self.root)
        with patch.object(dev, "run", partial(private_tools, self.chain)):
            snapshot = dev.prepare(self.root / "signed", self.root / "unsigned", self.path,
                                   self.pin, inputs["device"], PHONE)
            dev.sign(app, [], snapshot)
        self.assert_signed(app, {dev.APP: PREFIX + "." + ID, dev.TEAM: TEAM, TASK: True, DOMAIN: domains})
        for allowed in (None, domains[:1], ["*", 1]):
            with patch.dict(self.profile["Entitlements"], {DOMAIN: allowed}), \
                 self.assertRaises(dev.Refusal) as failure:
                dev.grants(self.profile, inputs["device"], PHONE, self.now)
            self.assertIn("Enable Associated Domains", failure.exception.fix)

    def test_store(self):
        sys.path.insert(0, str(source.parents[3] / "toolchain"))
        import mobile_release as release

        self.assertEqual(plistlib.loads(inputs["release"].encode()), {DOMAIN: domains})
        src, worker = self.root / "source", self.root / "worker"
        src.mkdir()
        (src / "app.contract").write_text('component Test:\n  view:\n    text "Test"\n')
        archive = worker / "App.xcarchive"
        app = self.make_app(archive / "Products/Applications")
        (archive / "Info.plist").write_bytes(plistlib.dumps({"ApplicationProperties": {}}))
        meta = dict(id=ID, name="Test", product="ios", platform="ios", version="1", build="1",
                    compiler="a" * 40, plan="b" * 64, rehearsal=False,
                    native=self.profile["UUID"])
        meta[GROUPS] = []
        expected = {dev.APP: TEAM + "." + ID, dev.TEAM: TEAM, TASK: False, DOMAIN: domains}
        permissions = {**expected, DOMAIN: "*"}
        profile = dict(self.profile, Entitlements=permissions)
        del profile["ProvisionedDevices"]
        env = dict(EXACT_APPLE_TEAM=TEAM, EXACT_APPLE_PROFILE=profile["UUID"], EXACT_STORE_CERT_SHA256=self.pin)

        def approve(value):
            with patch.dict(inputs["manifest"]["host"]["ios"], associatedDomains=value):
                (src / "app.json").write_bytes(release.encode(inputs["manifest"]))
            receipt = release.seal(worker, dict(meta, source=release.source_id(src)))
            return release.approve(src, worker, receipt, "ios", "", "")

        with patch.dict(release.os.environ, env, clear=True):
            for empty in (False, True, []):
                self.assertNotIn(DOMAIN, release.profile_grants(profile, approve(empty)))
                (worker / "input.json").unlink()
            approved = approve(domains)
            for allowed in ("*", ["*"], domains + ["applinks:other.example"]):
                with patch.dict(permissions, {DOMAIN: allowed}):
                    self.assertEqual(release.profile_grants(profile, approved), expected)
            for allowed in (None, domains[:1], ["*", 1]):
                with patch.dict(permissions, {DOMAIN: allowed}), \
                     self.assertRaisesRegex(ValueError, "Enable Associated Domains"):
                    release.profile_grants(profile, approved)
            path = self.root / "store.mobileprovision"
            path.write_bytes(self.cms(plistlib.dumps(profile)))
            identity = path, profile, release.profile_grants(profile, approved), self.sha1, NAME
            with patch.object(release, "apple_identity", return_value=identity), \
                 patch.object(release, "run", side_effect=lambda cmd, *args, **kw:
                              tool(cmd, "--keychain", self.chain, *args) if cmd == "codesign"
                              else tool(cmd, *args)):
                release.sign_archive(archive, approved, self.root)
            self.assert_signed(app, expected)
            for product in ("ios", "ios-archive"):
                with patch.dict(approved, product=product), patch.object(release, "check_distribution_leaf"):
                    release.distribution(app, approved)
                    with patch.dict(approved, associated_domains=domains[:1]), \
                         self.assertRaisesRegex(ValueError, DOMAIN):
                        release.distribution(app, approved)


if __name__ == "__main__":
    if sys.argv[1] == "sign":
        with patch.object(dev, "run", partial(private_tools, sys.argv[2])):
            dev.main()
        sys.exit()
    if sys.argv[1] == "domains":
        inputs = json.loads(sys.argv[2])
        domains = inputs["manifest"]["host"]["ios"]["associatedDomains"]
        suite = "Domains"
    elif sys.argv[1] == "publish":
        suite = "Publication"
    else:
        exact, app_dir, pack = map(Path, sys.argv[1:])
        suite = "Signing"
    unittest.main(argv=[sys.argv[0], suite], verbosity=2)
