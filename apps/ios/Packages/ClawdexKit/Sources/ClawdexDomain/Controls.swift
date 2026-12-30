import Foundation

/// What a setting of an agent is about. Mode, model and effort lead the options sheet, in that order.
public enum OptionCategory: String, Sendable, Codable { case mode, model, effort, other }

/// The value of a setting: text for a choice, a flag for a switch.
public enum OptionValue: Hashable, Sendable, Codable {
    case text(String)
    case flag(Bool)
}

/// One value a setting can take, with the access tier it stands for when the bridge names one.
public struct OptionChoice: Hashable, Sendable, Codable, Identifiable {
    public var id: String { value }
    public var value: String
    /// The agent's own name. Shown unchanged.
    public var name: String
    public var detail: String?
    /// Choices with the same group sit under one small header.
    public var group: String?
    /// Set only on choices that change how much the agent may do without asking. `.full` is tinted as a warning.
    public var access: AccessTier?
    public init(value: String, name: String, detail: String? = nil, group: String? = nil, access: AccessTier? = nil) {
        self.value = value
        self.name = name
        self.detail = detail
        self.group = group
        self.access = access
    }
}

/// One of the agent's own settings. A switch is drawn as a toggle; a selection as a segmented control (2 to 4 choices
/// without details) or a list. An option of a type or a category this app does not know is `.other` and a text without
/// choices: it is drawn and cannot be changed.
public struct SessionOption: Hashable, Sendable, Codable, Identifiable {
    public var id: String
    public var name: String
    public var detail: String?
    public var category: OptionCategory
    public var isSwitch: Bool
    public var value: OptionValue
    public var choices: [OptionChoice]
    public init(id: String, name: String, detail: String? = nil, category: OptionCategory = .other, isSwitch: Bool = false, value: OptionValue,
                choices: [OptionChoice] = []) {
        self.id = id
        self.name = name
        self.detail = detail
        self.category = category
        self.isSwitch = isSwitch
        self.value = value
        self.choices = choices
    }
    /// The chosen entry of a selection.
    public var current: OptionChoice? {
        guard case .text(let value) = value else { return nil }
        return choices.first { $0.value == value }
    }
}

/// A command an agent offers in a session, for the `/` menu.
public struct SlashCommand: Hashable, Sendable, Codable, Identifiable {
    public var id: String { name }
    /// Without the slash.
    public var name: String
    public var detail: String?
    /// What to type after it, shown faint after the name.
    public var hint: String?
    public init(name: String, detail: String? = nil, hint: String? = nil) {
        self.name = name
        self.detail = detail
        self.hint = hint
    }
}

/// Everything the options sheet and the composer menus show. All of it comes from the agent.
public struct SessionControls: Sendable, Codable, Equatable {
    public var options: [SessionOption]
    public var commands: [SlashCommand]
    /// Only from `LoadControls`: the value of the mode option a new session in that folder gets when the phone names
    /// none. Nil: nobody knows before the session exists; New session then says that the agent chooses.
    public var startMode: String?
    public init(options: [SessionOption] = [], commands: [SlashCommand] = [], startMode: String? = nil) {
        self.options = options
        self.commands = commands
        self.startMode = startMode
    }

    /// The first option of a category.
    public func option(_ category: OptionCategory) -> SessionOption? { options.first { $0.category == category } }

    /// The mode of a tier. Rule: the first choice of the wanted tier; else the first choice of the next stricter tier
    /// (full -> auto -> ask); else nil.
    public func mode(for tier: AccessTier) -> OptionChoice? {
        guard let modes = option(.mode)?.choices else { return nil }
        let fallbacks: [AccessTier] = switch tier {
        case .full: [.full, .auto, .ask]
        case .auto: [.auto, .ask]
        default: [.ask]
        }
        for wanted in fallbacks {
            if let match = modes.first(where: { $0.access == wanted }) { return match }
        }
        return nil
    }

    /// The mode New session shows as chosen before the person picks one. Whatever it shows is sent when the session
    /// is created, so a session starts in the mode the person saw or is not created at all. Rule, first match wins:
    /// 1. `phoneChoice`: the tier the person set for new sessions on this phone, when `mode(for:)` finds a mode;
    /// 2. `startMode`: what the computer says a new session in this folder gets, when it is one of the choices;
    /// 3. nil: nobody knows. New session says "<Agent> chooses the mode when the session starts" and sends no mode.
    /// The phone never picks full access by itself: only the person's own setting or the computer's answer can name
    /// it, and it is shown tinted before Send. A mode picked for one session is not remembered for the next.
    public func initialMode(phoneChoice: AccessTier?) -> OptionChoice? {
        if let phoneChoice, let match = mode(for: phoneChoice) { return match }
        return option(.mode)?.choices.first { $0.value == startMode }
    }
}
