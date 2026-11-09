import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.extras as PlasmaExtras
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.plasma.plasmoid

PlasmoidItem {
    id: root

    readonly property string bin: '"$HOME/.local/bin/yoga-book-modes"'
    readonly property string unit: "yoga-book-modes-tablet-switch.service"

    // Handlers restore a control's binding after a click, so a rejected change springs back.
    property var info: ({})
    readonly property bool loaded: info.running !== undefined
    readonly property bool running: info.running === "1"
    readonly property bool tablet: running && info.tablet_mode === "1"
    readonly property var tabletModes: (info.tablet_modes || "").split(",").filter(m => m.length > 0)

    readonly property var postures: [
        { name: "Tablet:Flat", label: i18n("Flat (folded all the way back)") },
        { name: "Tablet:Canvas", label: i18n("Canvas (folded back, upright)") },
        { name: "Book", label: i18n("Book (held sideways)") },
        { name: "Tent", label: i18n("Tent") },
        { name: "Stand", label: i18n("Stand") },
    ]

    function postureCounts(name) {
        return tabletModes.some(m => name === m || name.startsWith(m + ":"));
    }

    function shellQuote(text) {
        return "'" + String(text).replace(/'/g, "'\\''") + "'";
    }

    function setCommand(key, value) {
        return bin + " set " + shellQuote(key) + " " + shellQuote(value);
    }
    function set(key, value) {
        runner.run(setCommand(key, value));
    }

    function setPosture(name, counted) {
        // Spelled out, so unchecking one posture under `Tablet` keeps the other.
        const chosen = postures.map(p => p.name)
            .filter(n => n === name ? counted : postureCounts(n));
        set("tablet_modes", chosen.join(", "));
    }

    function postureLabel(mode) {
        if (!mode || mode === "unknown") {
            return i18n("Unknown");
        }
        return mode.split(":").join(" · ");
    }

    Plasmoid.icon: tablet ? "tablet" : "computer-laptop"
    Plasmoid.status: PlasmaCore.Types.ActiveStatus
    toolTipMainText: !running ? i18n("Tablet mode switch isn't running")
        : tablet ? i18n("Tablet mode") : i18n("Laptop mode")
    toolTipSubText: running ? i18n("%1, %2", postureLabel(info.mode), info.reason) : ""

    Plasma5Support.DataSource {
        id: status
        engine: "executable"
        connectedSources: [root.bin + " status"]
        interval: root.expanded ? 1000 : 3000
        onNewData: (source, data) => {
            const parsed = {};
            for (const line of data.stdout.split("\n")) {
                const at = line.indexOf("=");
                if (at > 0) {
                    parsed[line.slice(0, at)] = line.slice(at + 1);
                }
            }
            root.info = parsed;
        }
        function refresh() {
            for (const source of connectedSources) {
                updateSource(source);
            }
        }
    }

    Plasma5Support.DataSource {
        id: runner
        engine: "executable"
        property string error: ""
        onNewData: (source, data) => {
            disconnectSource(source);
            error = data["exit code"] === 0 ? "" : (data.stderr || data.stdout).trim();
            status.refresh();
        }
        function run(command) {
            connectSource(command);
        }
    }

    fullRepresentation: PlasmaExtras.Representation {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 20
        Layout.minimumHeight: heading.implicitHeight + content.implicitHeight + Kirigami.Units.largeSpacing * 2
        Layout.preferredHeight: Layout.minimumHeight
        Layout.maximumWidth: Kirigami.Units.gridUnit * 30
        collapseMarginsHint: true

        header: PlasmaExtras.PlasmoidHeading {
            id: heading
            RowLayout {
                anchors.fill: parent
                Kirigami.Icon {
                    source: Plasmoid.icon
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                ColumnLayout {
                    spacing: 0
                    Layout.fillWidth: true
                    Kirigami.Heading {
                        level: 2
                        text: root.toolTipMainText
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }
                    PlasmaComponents3.Label {
                        visible: root.running
                        text: root.info.reason || ""
                        opacity: 0.7
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }
                }
            }
        }

        PlasmaExtras.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 2
            visible: root.loaded && !root.running
            iconName: "tablet"
            text: i18n("The tablet mode switch isn't running")
            explanation: i18n("Without it, KWin guesses tablet mode from the connected devices.")
            helpfulAction: Kirigami.Action {
                icon.name: "media-playback-start"
                text: i18n("Start")
                onTriggered: runner.run("systemctl --user start " + root.unit)
            }
        }

        ColumnLayout {
            id: content
            visible: root.running
            anchors.fill: parent
            anchors.margins: Kirigami.Units.largeSpacing
            spacing: Kirigami.Units.smallSpacing

            Kirigami.FormLayout {
                Layout.fillWidth: true

                PlasmaComponents3.Label {
                    Kirigami.FormData.label: i18n("Posture:")
                    text: root.postureLabel(root.info.mode)
                }
                PlasmaComponents3.Label {
                    Kirigami.FormData.label: i18n("Hinge:")
                    text: !root.info.hinge || root.info.hinge === "unknown" ? i18n("Unknown") : i18n("%1°", root.info.hinge)
                }
                PlasmaComponents3.Label {
                    Kirigami.FormData.label: i18n("Keyboard:")
                    text: ({ detached: i18n("Detached"), top: i18n("Docked, top half"), bottom: i18n("Docked, bottom half") })[root.info.dock] || i18n("Unknown")
                }
                PlasmaComponents3.Label {
                    Kirigami.FormData.label: i18n("Attached:")
                    text: [root.info.monitors || "",
                           root.info.external_keyboard === "1" ? i18n("a keyboard") : ""]
                        .filter(t => t.length > 0).join(", ") || i18n("Nothing external")
                }

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                }

                PlasmaComponents3.ComboBox {
                    id: force
                    Kirigami.FormData.label: i18n("Tablet mode:")
                    textRole: "text"
                    valueRole: "value"
                    model: [
                        { value: "auto", text: i18n("Automatic") },
                        { value: "on", text: i18n("Always on") },
                        { value: "off", text: i18n("Always off") },
                    ]
                    currentIndex: Math.max(0, indexOfValue(root.info.force || "auto"))
                    onActivated: {
                        root.set("force", currentValue);
                        currentIndex = Qt.binding(() => Math.max(0, indexOfValue(root.info.force || "auto")));
                    }
                }

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                    Kirigami.FormData.label: i18n("Counts as tablet mode")
                }

                Repeater {
                    model: root.postures
                    delegate: PlasmaComponents3.CheckBox {
                        required property var modelData
                        text: modelData.label
                        enabled: force.currentValue === "auto"
                        checked: root.postureCounts(modelData.name)
                        onToggled: {
                            root.setPosture(modelData.name, checked);
                            checked = Qt.binding(() => root.postureCounts(modelData.name));
                        }
                    }
                }

                PlasmaComponents3.SpinBox {
                    Kirigami.FormData.label: i18n("Leave tablet below:")
                    enabled: force.currentValue === "auto"
                    from: 270
                    to: 340
                    stepSize: 5
                    value: Number(root.info.exit_angle || 330)
                    textFromValue: (value) => i18n("%1°", value)
                    valueFromText: (text) => parseInt(text)
                    onValueModified: {
                        root.set("exit_angle", value);
                        value = Qt.binding(() => Number(root.info.exit_angle || 330));
                    }
                }

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                    Kirigami.FormData.label: i18n("Stay in laptop mode while")
                }

                Repeater {
                    model: [
                        { key: "dock_forces_laptop", label: i18n("The keyboard is docked") },
                        { key: "external_keyboard_forces_laptop", label: i18n("A keyboard is connected") },
                    ]
                    delegate: PlasmaComponents3.CheckBox {
                        required property var modelData
                        text: modelData.label
                        enabled: force.currentValue === "auto"
                        checked: root.info[modelData.key] === "1"
                        onToggled: {
                            root.set(modelData.key, checked ? "true" : "false");
                            checked = Qt.binding(() => root.info[modelData.key] === "1");
                        }
                    }
                }

                Kirigami.Separator {
                    Kirigami.FormData.isSection: true
                    Kirigami.FormData.label: i18n("Monitors")
                }

                MonitorRules {
                    enabled: force.currentValue === "auto"
                    status: root.info
                    defaultKey: "external_monitor_forces_laptop"
                    defaultLabel: i18n("Stay in laptop mode with other monitors")
                    allowText: i18n("Allow tablet mode")
                    blockText: i18n("Stay in laptop mode")
                    setCommand: root.setCommand
                    run: command => runner.run(command)
                }
            }

            PlasmaComponents3.Label {
                visible: runner.error.length > 0
                text: runner.error
                color: Kirigami.Theme.negativeTextColor
                elide: Text.ElideRight
                Layout.fillWidth: true
            }

            Item {
                Layout.fillHeight: true
            }
        }
    }
}
