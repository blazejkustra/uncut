"""CPU, GPU, wakeups, memory and energy of a process and all its descendants on macOS, without sudo.

usage.py --pid 123 --seconds 60          measures for a minute
usage.py --pid 123                       measures until stdin closes
Prints one JSON object. CPU percentages are of one core.
"""
import argparse
import ctypes
import json
import os
import re
import select
import subprocess
import sys
import time

RUSAGE_INFO_V6 = 6
FIELDS = (
    "user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size phys_footprint "
    "proc_start_abstime proc_exit_abstime child_user_time child_system_time child_pkg_idle_wkups "
    "child_interrupt_wkups child_pageins child_elapsed_abstime diskio_bytesread diskio_byteswritten "
    "qos_default qos_maintenance qos_background qos_utility qos_legacy qos_user_initiated qos_user_interactive "
    "billed_system_time serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles "
    "billed_energy serviced_energy interval_max_phys_footprint runnable_time flags user_ptime system_ptime "
    "pinstructions pcycles energy_nj penergy_nj"
).split()
SHARED_PROCESSES = ("WindowServer", "VTDecoderXPCService", "VTEncoderXPCService", "coreaudiod")
DECODER = "VTDecoderXPCService"
IDLE_DECODER_SECONDS = 0.1
GPU_POLL_SECONDS = 1.0


class Rusage(ctypes.Structure):
    _fields_ = [("uuid", ctypes.c_uint8 * 16), *[(name, ctypes.c_uint64) for name in FIELDS], ("rest", ctypes.c_uint64 * 32)]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
libsystem = ctypes.CDLL("/usr/lib/libSystem.dylib")


def seconds_per_tick():
    base = Timebase()
    libsystem.mach_timebase_info(ctypes.byref(base))
    return base.numer / base.denom / 1e9


TICK = seconds_per_tick()


def rusage(pid):
    info = Rusage()
    return info if libproc.proc_pid_rusage(pid, RUSAGE_INFO_V6, ctypes.byref(info)) == 0 else None


def counters(info):
    return {
        "cpu": (info.user_time + info.system_time) * TICK,
        "idle_wakeups": info.pkg_idle_wkups,
        "interrupt_wakeups": info.interrupt_wkups,
        "energy_j": info.energy_nj / 1e9,
        "megacycles": info.cycles / 1e6,
    }


def ps_time_seconds(text):
    days, _, clock = text.rpartition("-")
    total = 0.0
    for part in clock.split(":"):
        total = total * 60 + float(part)
    return total + (int(days) * 86400 if days else 0)


def process_table():
    out = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,rss=,time=,comm="], capture_output=True, text=True).stdout
    rows = {}
    for line in out.splitlines():
        pid, ppid, rss, cpu, command = line.split(None, 4)
        rows[int(pid)] = {"ppid": int(ppid), "rss": int(rss), "cpu": ps_time_seconds(cpu), "command": command}
    return rows


def descendants(rows, root):
    found = {root}
    frontier = [root]
    while frontier:
        parent = frontier.pop()
        for pid, row in rows.items():
            if row["ppid"] == parent and pid not in found:
                found.add(pid)
                frontier.append(pid)
    return found


def gpu_seconds():
    """GPU seconds so far per (client, queue), with the process that owns it."""
    out = subprocess.run(["ioreg", "-r", "-c", "AGXDeviceUserClient", "-l", "-w0"], capture_output=True, text=True).stdout
    usage = {}
    for block in out.split("+-o AGXDeviceUserClient")[1:]:
        owner = re.search(r'"IOUserClientCreator" = "pid (\d+),', block)
        client = re.search(r"id (0x[0-9a-f]+)", block)
        if not owner or not client:
            continue
        for index, nanos in enumerate(re.findall(r'"accumulatedGPUTime"=(\d+)', block)):
            usage[(client.group(1), index)] = (int(owner.group(1)), int(nanos) / 1e9)
    return usage


class Growth:
    """Adds up counters that only grow, for things that may appear or vanish while we watch."""

    def __init__(self):
        self.first = {}
        self.last = {}

    def see(self, key, value, started_with=None):
        self.first.setdefault(key, value if started_with is None else started_with)
        self.last[key] = value

    def total(self, keep=lambda key: True):
        return sum(self.last[key] - self.first[key] for key in self.last if keep(key))


class Watch:
    def __init__(self, root):
        self.root = root
        self.members = set()
        self.growth = {name: Growth() for name in ("cpu", "idle_wakeups", "interrupt_wakeups", "energy_j", "megacycles")}
        self.gpu = Growth()
        self.gpu_owner = {}
        self.everyone = Growth()
        self.commands = {}
        self.peak_rss = 0
        self.peak_footprint = 0
        self.decoders = {}
        self.samples = 0

    def sample_processes(self):
        rows = process_table()
        ours = descendants(rows, self.root)
        first_sample = self.samples == 0
        rss = footprint = 0
        for pid in ours:
            info = rusage(pid)
            if info is None:
                continue
            is_new = pid not in self.members
            self.members.add(pid)
            for name, value in counters(info).items():
                self.growth[name].see(pid, value, 0 if is_new and not first_sample else None)
            rss += info.resident_size
            footprint += info.phys_footprint
        for pid, row in rows.items():
            self.everyone.see(pid, row["cpu"])
            self.commands[pid] = os.path.basename(row["command"])
        self.sample_decoders(rows)
        self.peak_rss = max(self.peak_rss, rss)
        self.peak_footprint = max(self.peak_footprint, footprint)
        self.samples += 1

    def sample_decoders(self, rows):
        for pid, row in rows.items():
            info = rusage(pid) if row["command"].endswith("/" + DECODER) else None
            if info is None:
                continue
            decoder = self.decoders.setdefault(pid, {"first": info, "peak": 0})
            decoder["last"] = info
            decoder["peak"] = max(decoder["peak"], info.phys_footprint)

    def busy_decoders(self):
        """Every app has a decoder service of its own; the one we watch is among those at work."""
        for decoder in self.decoders.values():
            spent = {name: value - counters(decoder["first"])[name] for name, value in counters(decoder["last"]).items()}
            if spent["cpu"] > IDLE_DECODER_SECONDS:
                yield spent["megacycles"], decoder["peak"]

    def sample_gpu(self):
        first_sample = not self.gpu.last
        for key, (pid, seconds) in gpu_seconds().items():
            self.gpu_owner[key] = pid
            is_new = key not in self.gpu.last
            self.gpu.see(key, seconds, 0 if is_new and not first_sample else None)

    def of_process(self, name):
        return self.everyone.total(lambda pid: self.commands[pid] == name)

    def busiest_others(self, wall):
        others = {}
        for pid in self.everyone.last:
            if pid not in self.members:
                spent = self.everyone.last[pid] - self.everyone.first[pid]
                others[self.commands[pid]] = others.get(self.commands[pid], 0) + spent
        ranked = sorted(others.items(), key=lambda pair: -pair[1])[:4]
        return {name: round(100 * spent / wall, 1) for name, spent in ranked}

    def report(self, wall):
        per_second = lambda name: round(self.growth[name].total() / wall, 2)
        decoders = list(self.busy_decoders())
        by_command = {}
        for pid in self.members:
            spent = self.growth["cpu"].last[pid] - self.growth["cpu"].first[pid]
            name = self.commands[pid]
            by_command[name] = round(by_command.get(name, 0) + 100 * spent / wall, 2)
        return {
            "seconds": round(wall, 2),
            "cpuPercent": round(100 * self.growth["cpu"].total() / wall, 2),
            "cpuSeconds": round(self.growth["cpu"].total(), 2),
            "cpuByProcess": by_command,
            "gpuPercent": round(100 * self.gpu.total(lambda key: self.gpu_owner[key] in self.members) / wall, 2),
            "idleWakeupsPerSecond": per_second("idle_wakeups"),
            "interruptWakeupsPerSecond": per_second("interrupt_wakeups"),
            "watts": per_second("energy_j"),
            "megacyclesPerSecond": per_second("megacycles"),
            "decoderMegacyclesPerSecond": round(sum(cycles for cycles, _ in decoders) / wall, 2),
            "decoderPeakFootprintMb": round(sum(peak for _, peak in decoders) / 2**20),
            "peakRssMb": round(self.peak_rss / 2**20),
            "peakFootprintMb": round(self.peak_footprint / 2**20),
            "processes": len(self.members),
            "sharedCpuPercent": {name: round(100 * self.of_process(name) / wall, 2) for name in SHARED_PROCESSES},
            "busiestOthersCpuPercent": self.busiest_others(wall),
            **machine_state(),
        }


def machine_state():
    power = subprocess.run(["pmset", "-g", "batt"], capture_output=True, text=True).stdout
    source = re.search(r"'(.+?)'", power)
    return {"load": [round(value, 1) for value in os.getloadavg()], "power": source.group(1) if source else "unknown"}


def stdin_closed(wait):
    readable, _, _ = select.select([sys.stdin], [], [], wait)
    return bool(readable) and sys.stdin.read(1) == ""


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--pid", type=int, required=True)
    options.add_argument("--seconds", type=float)
    options.add_argument("--every", type=float, default=0.5)
    args = options.parse_args()

    watch = Watch(args.pid)
    watch.sample_gpu()
    watch.sample_processes()
    started = time.monotonic()
    print("ready", file=sys.stderr, flush=True)
    next_gpu = started + GPU_POLL_SECONDS
    finished = False
    while not finished:
        if args.seconds:
            left = args.seconds - (time.monotonic() - started)
            time.sleep(max(0, min(args.every, left)))
            finished = left <= args.every
        else:
            finished = stdin_closed(args.every)
        watch.sample_processes()
        if finished or time.monotonic() >= next_gpu:
            watch.sample_gpu()
            next_gpu = time.monotonic() + GPU_POLL_SECONDS
    print(json.dumps(watch.report(time.monotonic() - started)))


if __name__ == "__main__":
    main()
