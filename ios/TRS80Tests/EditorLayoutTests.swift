import CoreGraphics
import Testing
@testable import TRS80

/// How the editor shares its height out, checked as rules rather than as numbers that happen to
/// come out right.
///
/// In points: controls 300 high, tabs 60 and a status bar 50, with the source and the open panel
/// given 100 at least and the panel 400 at most, and the chat 250 at least.
struct EditorLayoutTests {
    private let top: CGFloat = 300
    private let tabs: CGFloat = 60
    private let status: CGFloat = 50
    private let least: CGFloat = 100
    private let most: CGFloat = 400
    private let chat: CGFloat = 250

    private func share(
        _ visible: CGFloat,
        open: Bool = true,
        typing: Bool = false,
        chat: CGFloat = 0,
        chatting: Bool = false
    ) -> Split {
        Split.of(
            visible: visible,
            top: top,
            tabs: tabs,
            status: status,
            open: open,
            typing: typing,
            least: least,
            most: most,
            chat: chat,
            chatting: chatting
        )
    }

    /// Enough for the source and the open panel at their least, with nothing left over.
    private var roomy: CGFloat { top + tabs + status + 2 * least }

    /// The same, with the chat open.
    private var roomyChat: CGFloat { top + tabs + status + least + chat }

    @Test func aTallEditorGivesThePanelItsMostAndTheSourceTheRest() {
        let s = share(2000)
        #expect(s.body == most)
        #expect(s.source == 2000 - top - tabs - status - most)
    }

    @Test func aShorterEditorSharesWhatIsLeftEvenlyBetweenTheSourceAndThePanel() {
        #expect(share(top + tabs + status + 300) == Split(source: 150, body: 150))
    }

    @Test func foldingThePanelGivesItsRoomToTheSourceRatherThanLeavingAGap() {
        for visible in [roomy, 800, 2000] {
            let open = share(visible)
            let folded = share(visible, open: false)
            #expect(folded.body == 0)
            #expect(folded.source == open.source + open.body, "at \(visible)")
        }
    }

    // Filled exactly, so the column does not scroll and the status bar sits right under it.
    @Test func withRoomForThemThePartsFillExactlyTheHeightThatShows() {
        for visible in stride(from: roomy, through: 3000, by: 7) {
            for open in [true, false] {
                let s = share(visible, open: open)
                #expect(top + s.source + tabs + s.body + status == visible, "at \(visible)")
            }
        }
    }

    // Below that, the column scrolls instead: a source a line high is no source at all.
    @Test func shortOfRoomTheSourceAndTheOpenPanelKeepTheirLeast() {
        for visible in stride(from: CGFloat(0), to: roomy, by: 1) {
            let s = share(visible)
            #expect(s.source >= least, "the source at \(visible)")
            #expect(s.body >= least, "the panel at \(visible)")
            let column = top + s.source + tabs + s.body + status
            #expect(column > visible, "more than shows at \(visible)")
            let folded = share(visible, open: false)
            #expect(folded.body == 0, "folded at \(visible)")
            #expect(folded.source >= least, "the folded source at \(visible)")
        }
    }

    // A bigger window, or the keyboard going down, only ever gives room.
    @Test func moreOfTheEditorOnTheScreenNeverMeansLessOfAnything() {
        for chat in [0, chat] {
            for open in [true, false] {
                var last = share(0, open: open, chat: chat)
                for visible in stride(from: CGFloat(1), through: 3000, by: 1) {
                    let s = share(visible, open: open, chat: chat)
                    #expect(s.source >= last.source, "the source at \(visible)")
                    #expect(s.body >= last.body, "the panel at \(visible)")
                    last = s
                }
            }
        }
    }

    // In the least another panel is given, the chat would be its prompt and nothing else.
    @Test func theOpenChatKeepsRoomForAConversationHoweverShortTheEditor() {
        for visible in stride(from: CGFloat(0), to: roomyChat, by: 1) {
            let s = share(visible, chat: chat)
            #expect(s.body >= chat, "the chat at \(visible)")
            #expect(s.source >= least, "the source at \(visible)")
            #expect(top + s.source + tabs + s.body + status > visible, "more than shows at \(visible)")
        }
    }

    // A conversation uses whatever it is given, so the chat is not held to the panels' most.
    @Test func theOpenChatHasHalfOfWhatIsLeftPastTheMostOfTheOtherPanels() {
        let rest = 2000 - top - tabs - status
        #expect(share(2000, chat: chat) == Split(source: rest - rest / 2, body: rest / 2))
        #expect(share(2000, chat: chat).body > most)
        for visible in stride(from: roomyChat, through: 3000, by: 7) {
            let s = share(visible, chat: chat)
            #expect(top + s.source + tabs + s.body + status == visible, "at \(visible)")
        }
    }

    @Test func aFoldedChatGivesTheSourceItsRoomAsAnyPanelDoes() {
        for visible in [0, roomyChat, 2000] {
            #expect(share(visible, open: false, chat: chat) == share(visible, open: false), "at \(visible)")
        }
    }

    // The keyboard is up for the chat's prompt: the prompt and the newest of the conversation are
    // what has to show, and the source waits at no height for the keyboard to go.
    @Test func whileChattingTheOpenPanelHasTheWholeOfWhatShows() {
        for visible in [least, top - 1, 700] {
            #expect(share(visible, chat: chat, chatting: true) == Split(source: 0, body: visible), "at \(visible)")
        }
        #expect(share(1, chat: chat, chatting: true) == Split(source: 0, body: least))
    }

    // The keyboard can leave less than the controls need, and the lines being typed still show.
    @Test func whileTypingTheSourceHasTheWholeOfWhatShows() {
        for visible in [least, top - 1, 700] {
            for open in [true, false] {
                let s = share(visible, open: open, typing: true)
                #expect(s == Split(source: visible, body: 0), "at \(visible)")
            }
        }
    }

    // Never squeezed to nothing under the caret.
    @Test func whileTypingTheSourceKeepsItsLeastHoweverLittleShows() {
        for visible in [0, 1, least - 1] {
            #expect(share(visible, typing: true) == Split(source: least, body: 0), "at \(visible)")
        }
    }
}

/// When letting go of the editor's top bar closes the editor, checked as rules. In points, for an
/// editor 800 high, a quarter of which is 200.
struct EditorDragTests {
    private let height: CGFloat = 800
    private var quarter: CGFloat { height / 4 }
    private let flick = EditorDrag.flick

    private func closes(_ pulled: CGFloat, speed: CGFloat = 0) -> Bool {
        EditorDrag.closes(pulled: pulled, speed: speed, height: height)
    }

    // Let go gently, short of a quarter, it was a nudge rather than a close.
    @Test func aShortSlowPullSpringsBack() {
        for pulled in [1, 40, quarter] {
            for speed in [-flick / 2, 0, flick / 2] {
                #expect(!closes(pulled, speed: speed), "\(pulled) at \(speed)")
            }
        }
    }

    @Test func aPullPastAQuarterOfTheHeightCloses() {
        for pulled in [quarter + 1, height / 2, height] {
            for speed in [-flick / 2, 0, flick / 2] {
                #expect(closes(pulled, speed: speed), "\(pulled) at \(speed)")
            }
        }
    }

    @Test func aFlickDownClosesHoweverShort() {
        for pulled in [1, 10, quarter] {
            #expect(closes(pulled, speed: flick), "\(pulled)")
            #expect(closes(pulled, speed: 3 * flick), "\(pulled) faster")
        }
    }

    // A change of mind: the bar went most of the way down and was thrown back up.
    @Test func pulledPastAQuarterAndThenFlungBackUpItStays() {
        for pulled in [quarter + 1, height / 2, height] {
            #expect(!closes(pulled, speed: -flick), "\(pulled)")
            #expect(!closes(pulled, speed: -3 * flick), "\(pulled) faster")
        }
    }

    @Test func aDragThatEndsAboveWhereItBeganNeverCloses() {
        for pulled in [0, -1, -quarter, -height] {
            for speed in [-3 * flick, 0, flick, 3 * flick] {
                #expect(!closes(pulled, speed: speed), "\(pulled) at \(speed)")
            }
        }
    }

    // Before it has been laid out, there is no quarter to pass.
    @Test func anEditorWithNoHeightNeverCloses() {
        for pulled in [1, quarter, height] {
            for speed in [0, 3 * flick] {
                #expect(!EditorDrag.closes(pulled: pulled, speed: speed, height: 0))
            }
        }
    }

    @Test func morePullOrMoreSpeedDownNeverTurnsACloseIntoAStay() {
        for pulled in stride(from: -quarter, through: 2 * height, by: 20) {
            for speed in stride(from: -3 * flick, through: 3 * flick, by: 100) {
                guard closes(pulled, speed: speed) else { continue }
                #expect(closes(pulled + 20, speed: speed), "\(pulled) + 20 at \(speed)")
                #expect(closes(pulled, speed: speed + 100), "\(pulled) at \(speed) + 100")
            }
        }
    }
}
