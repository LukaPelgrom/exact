"""Drive the workout companion on the smallest and largest watch, each paired with a phone.

Run `make -f host/trials/watchos/Makefile observe` from the checkout root. It needs `axe`
(https://github.com/cameroncooke/AXe) to read accessibility and tap. It creates its own
simulators and deletes them."""

import json
import subprocess
import sys
import time

PHONE_APP = "target/watch-trial/Phone.app"
WATCH_APP = PHONE_APP + "/Watch/WatchTrial.app"
PHONE_ID = "dev.exact.workout"
WATCH_ID = PHONE_ID + ".watchkitapp"
WATCHES = ("Apple Watch SE 3 (40mm)", "Apple Watch Ultra 4 (49mm)")

FIRST = {"Set 1 · 8 reps": True, "Done": True, "Restart": False}
SECOND = {"Set 2 · 12 reps": True, "Done": True, "Restart": True}
COMPLETE = {"Complete": True, "Done": False, "Restart": True}


def run(*args, timeout=60):
    done = subprocess.run(args, check=True, text=True, stdout=subprocess.PIPE, timeout=timeout)
    return done.stdout.strip()


def simctl(*args):
    return run("xcrun", "simctl", *args, timeout=600)


class Watch:
    def __init__(self, udid):
        self.udid = udid

    def controls(self):
        """The text and buttons that accessibility sees, by label."""
        found = {}

        def visit(node):
            if node["type"] in ("StaticText", "Button"):
                found[node["AXLabel"]] = node
            for child in node.get("children") or []:
                visit(child)

        self.screen, = json.loads(run("axe", "describe-ui", "--udid", self.udid))
        visit(self.screen)
        return found

    def expect(self, state):
        deadline = time.monotonic() + 60
        while True:
            controls = self.controls()
            shown = {label: node["enabled"] for label, node in controls.items()}
            if shown == state:
                check_layout(self.screen["frame"], controls)
                return
            if time.monotonic() > deadline:
                sys.exit(f"Expected {state}, found {shown}.")
            time.sleep(0.5)

    def press(self, label):
        run("axe", "tap", "--label", label, "--udid", self.udid)

    def launch(self):
        simctl("launch", "--terminate-running-process", self.udid, WATCH_ID)


def check_layout(screen, controls):
    """Each control is on the screen in full, clear of the one above, and buttons are centred."""
    width, height = screen["width"], screen["height"]
    end = 0
    for label, node in sorted(controls.items(), key=lambda item: item[1]["frame"]["y"]):
        frame = node["frame"]
        print(f"{width}x{height} {label}: {frame}")
        if frame["x"] < 0 or frame["x"] + frame["width"] > width:
            sys.exit(f"{label} is cut off at the side.")
        if frame["y"] < end + 4 or frame["y"] + frame["height"] > height:
            sys.exit(f"{label} is too near another control or the end of the screen.")
        if node["type"] == "Button":
            if frame["height"] < 44:
                sys.exit(f"{label} is less than 44 points high.")
            if abs(2 * frame["x"] + frame["width"] - width) > 1:
                sys.exit(f"{label} is off centre.")
        end = frame["y"] + frame["height"]


def observe(watch, phone):
    watch.launch()
    watch.expect(FIRST)
    watch.press("Done")
    watch.expect(SECOND)
    watch.press("Done")
    watch.expect(COMPLETE)
    watch.press("Restart")
    watch.expect(FIRST)
    watch.press("Done")
    watch.expect(SECOND)
    simctl("shutdown", phone)
    watch.launch()
    watch.expect(SECOND)
    watch.press("Done")
    watch.expect(COMPLETE)
    watch.launch()
    watch.expect(COMPLETE)


def main():
    for model in WATCHES:
        devices = []
        try:
            devices.append(simctl("create", "exact-watch", model))
            devices.append(simctl("create", "exact-watch-phone", "iPhone 18 Pro"))
            simctl("pair", *devices)
            for device in devices:
                simctl("bootstatus", device, "-b")
            watch, phone = devices
            simctl("install", phone, PHONE_APP)
            simctl("install", watch, WATCH_APP)
            simctl("launch", phone, PHONE_ID)
            observe(Watch(watch), phone)
            print(f"{model} passed")
        finally:
            for device in devices:
                try:
                    simctl("delete", device)
                except subprocess.SubprocessError as error:
                    print(f"Could not delete the simulator {device}: {error}", file=sys.stderr)


if __name__ == "__main__":
    main()
