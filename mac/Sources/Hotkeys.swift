import Carbon.HIToolbox

/// System-wide shortcuts. This older API needs no Accessibility permission.
final class Hotkeys {
    private static var actions: [UInt32: () -> Void] = [:]
    private static var installed = false

    /// Returns false if another app already owns the shortcut.
    static func add(key: Int, modifiers: Int, action: @escaping () -> Void) -> Bool {
        if !installed {
            var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
            InstallEventHandler(GetApplicationEventTarget(), { _, event, _ in
                var id = EventHotKeyID()
                GetEventParameter(event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                                  nil, MemoryLayout<EventHotKeyID>.size, nil, &id)
                Hotkeys.actions[id.id]?()
                return noErr
            }, 1, &spec, nil, nil)
            installed = true
        }
        let id = UInt32(actions.count + 1)
        var ref: EventHotKeyRef?
        let status = RegisterEventHotKey(UInt32(key), UInt32(modifiers), EventHotKeyID(signature: 0x4657_4F50, id: id),
                                         GetApplicationEventTarget(), 0, &ref)
        guard status == noErr else { return false }
        actions[id] = action
        return true
    }
}
