import CoreGraphics
import Foundation

func parentOf(_ pid: pid_t) -> pid_t {
  var info = proc_bsdinfo()
  let size = Int32(MemoryLayout<proc_bsdinfo>.size)
  return proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size ? pid_t(info.pbi_ppid) : 0
}

func belongs(_ pid: pid_t, to root: pid_t) -> Bool {
  var current = pid
  while current > 1 {
    if current == root { return true }
    current = parentOf(current)
  }
  return false
}

func hasWindowOnScreen(_ root: pid_t) -> Bool {
  let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
  return windows.contains { window in
    let layer = window[kCGWindowLayer as String] as? Int ?? -1
    let owner = window[kCGWindowOwnerPID as String] as? pid_t ?? 0
    return layer == 0 && belongs(owner, to: root)
  }
}

let root = pid_t(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(60)
while !hasWindowOnScreen(root) && Date() < deadline { usleep(3000) }
print(hasWindowOnScreen(root) ? Date().timeIntervalSince1970 * 1000 : -1)
