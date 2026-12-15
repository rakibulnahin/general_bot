// ============================================================================
// FILE SUMMARY: Choreographed, animated floating Golden Smiley `OrbCompanion`
// UI: smooth enter/exit spring bloom into and out of the Smiley Orb (waiting
// for exit transitions before shrinking the native OS window), staggered
// 38-deg radial chat arc fan-out/fold-in, tactile Orb bounce, cursor-tracking
// blinking face, draggable header, mode tab transitions, and History drawer.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx.
//   - Connects to: useAppStore, useChatStore, MessageList, Composer, and all
//     tool drawers (FindModePanel, PrivacyDashboard, GuardrailsManager,
//     ModelManager, MemoryDrawer, AuditLogDrawer, SettingsModal).
// ============================================================================

import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Cpu,
  FolderSearch,
  History,
  MessageSquare,
  Minus,
  Pin,
  Plus,
  Settings,
  Shield,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type WheelEvent as ReactWheelEvent,
} from "react";
import { deleteChat, togglePinChat } from "../../shared/lib/tauriClient";
import { Composer } from "../chat/Composer";
import { MessageList } from "../chat/MessageList";
import { useChatStore } from "../chat/useChatStore";
import { GuardrailsManager } from "../guardrails/GuardrailsManager";
import { AuditLogDrawer } from "../memory-audit/AuditLogDrawer";
import { MemoryDrawer } from "../memory-audit/MemoryDrawer";
import { ModelManager } from "../models/ModelManager";
import { PrivacyDashboard } from "../privacy/PrivacyDashboard";
import { FindModePanel } from "../search-citations/FindModePanel";
import { SettingsModal } from "../settings/SettingsModal";
import { useAppStore, type ActiveDrawer } from "./useAppStore";

const RING_RADIUS = 122;
const RING_STEP_DEG = 38;
const CARD_EXIT_MS = 310;
const HIST_EXIT_MS = 270;
const RING_EXIT_MS = 380;

const NAV_TABS: Array<{
  id: ActiveDrawer;
  label: string;
  title: string;
}> = [
  { id: "none", label: "Chat", title: "Active Chat Conversation" },
  { id: "find", label: "Files", title: "Instant Local File Search (No AI Needed)" },
  { id: "guardrails", label: "Rules", title: "Global & Per-Chat Folder Guardrails" },
  { id: "privacy", label: "Privacy", title: "Two-Lane Privacy & Outbound Egress Log" },
  { id: "models", label: "AI", title: "Local LLM & Embedding Runtime" },
  { id: "settings", label: "Setup", title: "Watched Folders, Web Provider & Backup" },
];

export function OrbCompanion() {
  // OrbCompanion() orchestrates smooth open/close spring animations and native OS window morphing around the floating Smiley Orb
  // Called from: frontend/src/app/App.tsx
  // Connects to: useAppStore, useChatStore, Tauri window dragging, and all backend-wired feature panels
  const {
    activeDrawer,
    activeLocalModel,
    localRuntimeOnline,
    webSummarizer,
    setDrawer,
    syncWindowMode,
    quitApplication,
  } = useAppStore();

  const {
    chats,
    activeChatId,
    isStreaming,
    selectChat,
    startNewChat,
    refreshChatList,
    pendingPermission,
    pendingQueryPreview,
  } = useChatStore();

  const [ringOpen, setRingOpen] = useState(false);
  const [chatOpen, setChatOpen] = useState(true);
  const [histOpen, setHistOpen] = useState(false);
  const [selIndex, setSelIndex] = useState(0);
  const [histQuery, setHistQuery] = useState("");
  const [faceOffset, setFaceOffset] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [orbBouncing, setOrbBouncing] = useState(false);
  const [viewportWidth, setViewportWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 560
  );

  // Choreographed mount + visibility states so enter/exit transitions fully play before window shrink
  const [cardMounted, setCardMounted] = useState(true);
  const [cardVisible, setCardVisible] = useState(false);
  const [histMounted, setHistMounted] = useState(false);
  const [histVisible, setHistVisible] = useState(false);
  const [ringMounted, setRingMounted] = useState(false);
  const [ringExpanded, setRingExpanded] = useState(false);

  const orbRef = useRef<HTMLButtonElement | null>(null);
  const leaveTimerRef = useRef<number | null>(null);
  const cardExitTimerRef = useRef<number | null>(null);
  const histExitTimerRef = useRef<number | null>(null);
  const ringExitTimerRef = useRef<number | null>(null);
  const bounceTimerRef = useRef<number | null>(null);
  const wheelAccRef = useRef(0);
  const lastWheelRef = useRef(0);

  function triggerOrbBounce(): void {
    // triggerOrbBounce() plays a brief tactile jelly-bounce on the Smiley Orb when toggling panels
    // Called from: Orb click, radial pill click, minimize button, and Escape key handler
    // Connects to: orbBouncing CSS class (.orb-btn.bouncing) in globals.css
    if (bounceTimerRef.current !== null) {
      window.clearTimeout(bounceTimerRef.current);
    }
    setOrbBouncing(false);
    window.requestAnimationFrame(() => {
      setOrbBouncing(true);
      bounceTimerRef.current = window.setTimeout(() => {
        setOrbBouncing(false);
      }, 430);
    });
  }

  function collapseToOrb(): void {
    // collapseToOrb() minimizes Chat, History, Tool Drawers, and Radial Ring so only the floating Smiley Orb remains
    // Called from: OS window focus-loss listener, window blur listener, and transparent backdrop clicks in OrbCompanion
    // Connects to: setChatOpen, setHistOpen, setRingOpen, setDrawer, and triggerOrbBounce()
    if (pendingPermission || pendingQueryPreview) {
      return;
    }
    if (chatOpen || histOpen || ringOpen || activeDrawer !== "none") {
      triggerOrbBounce();
      setHistOpen(false);
      setRingOpen(false);
      setDrawer("none");
      setChatOpen(false);
    }
  }

  useEffect(() => {
    let unlistenFocus: (() => void) | null = null;
    let disposed = false;

    function handleWindowBlur(): void {
      // handleWindowBlur() collapses the companion to the Smiley Orb when the user clicks outside onto another app or desktop
      // Called from: window 'blur' event and Tauri onFocusChanged(false) listener
      // Connects to: collapseToOrb() in OrbCompanion
      collapseToOrb();
    }

    void getCurrentWindow()
      .onFocusChanged(({ payload: focused }) => {
        if (!focused && !disposed) {
          handleWindowBlur();
        }
      })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
        } else {
          unlistenFocus = unlisten;
        }
      })
      .catch(() => {
        // Fallback to standard DOM blur listener below
      });

    window.addEventListener("blur", handleWindowBlur);
    return () => {
      disposed = true;
      window.removeEventListener("blur", handleWindowBlur);
      if (unlistenFocus) {
        unlistenFocus();
      }
    };
  }, [chatOpen, histOpen, ringOpen, activeDrawer, pendingPermission, pendingQueryPreview, setDrawer]);

  useEffect(() => {
    function updateViewportSize(): void {
      // updateViewportSize() tracks live WebView innerWidth so spring-in animations begin right after OS window expansion
      // Called from: ResizeObserver and window resize listener in OrbCompanion
      // Connects to: viewportWidth state guarding enter animations
      setViewportWidth(window.innerWidth);
    }

    updateViewportSize();
    const ro = new ResizeObserver(() => updateViewportSize());
    ro.observe(document.documentElement);
    window.addEventListener("resize", updateViewportSize);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", updateViewportSize);
    };
  }, []);

  useEffect(() => {
    if (!activeChatId || chats.length === 0) {
      return;
    }
    const idx = chats.findIndex((c) => c.id === activeChatId);
    if (idx >= 0) {
      setSelIndex(idx);
    }
  }, [activeChatId, chats]);

  const showMainCard =
    chatOpen ||
    activeDrawer !== "none" ||
    Boolean(pendingPermission) ||
    Boolean(pendingQueryPreview);

  const wantStandaloneHist = !showMainCard && histOpen;
  const wantRadialRing = !showMainCard && !histOpen && ringOpen;

  // 1. Choreograph Main Chat/Tools Card enter & exit (spring out of Orb / fold back into Orb)
  useEffect(() => {
    if (cardExitTimerRef.current !== null) {
      window.clearTimeout(cardExitTimerRef.current);
      cardExitTimerRef.current = null;
    }

    if (showMainCard) {
      if (viewportWidth < 460) {
        return;
      }
      setCardMounted(true);
      let raf2 = 0;
      const raf1 = window.requestAnimationFrame(() => {
        raf2 = window.requestAnimationFrame(() => {
          setCardVisible(true);
        });
      });
      return () => {
        window.cancelAnimationFrame(raf1);
        window.cancelAnimationFrame(raf2);
      };
    }

    setCardVisible(false);
    if (cardMounted) {
      cardExitTimerRef.current = window.setTimeout(() => {
        setCardMounted(false);
      }, CARD_EXIT_MS);
    }
    return () => {
      if (cardExitTimerRef.current !== null) {
        window.clearTimeout(cardExitTimerRef.current);
      }
    };
  }, [showMainCard, viewportWidth, cardMounted]);

  // 2. Choreograph Standalone Right-Click History Popover enter & exit
  useEffect(() => {
    if (histExitTimerRef.current !== null) {
      window.clearTimeout(histExitTimerRef.current);
      histExitTimerRef.current = null;
    }

    if (wantStandaloneHist) {
      if (viewportWidth < 310) {
        return;
      }
      setHistMounted(true);
      let raf2 = 0;
      const raf1 = window.requestAnimationFrame(() => {
        raf2 = window.requestAnimationFrame(() => {
          setHistVisible(true);
        });
      });
      return () => {
        window.cancelAnimationFrame(raf1);
        window.cancelAnimationFrame(raf2);
      };
    }

    setHistVisible(false);
    if (histMounted) {
      histExitTimerRef.current = window.setTimeout(() => {
        setHistMounted(false);
      }, HIST_EXIT_MS);
    }
    return () => {
      if (histExitTimerRef.current !== null) {
        window.clearTimeout(histExitTimerRef.current);
      }
    };
  }, [wantStandaloneHist, viewportWidth, histMounted]);

  // 3. Choreograph 38-deg Radial Recent-Chats Arc fan-out & fold-back
  useEffect(() => {
    if (ringExitTimerRef.current !== null) {
      window.clearTimeout(ringExitTimerRef.current);
      ringExitTimerRef.current = null;
    }

    if (wantRadialRing) {
      if (viewportWidth < 360) {
        return;
      }
      setRingMounted(true);
      let raf2 = 0;
      const raf1 = window.requestAnimationFrame(() => {
        raf2 = window.requestAnimationFrame(() => {
          setRingExpanded(true);
        });
      });
      return () => {
        window.cancelAnimationFrame(raf1);
        window.cancelAnimationFrame(raf2);
      };
    }

    setRingExpanded(false);
    if (ringMounted) {
      ringExitTimerRef.current = window.setTimeout(() => {
        setRingMounted(false);
      }, RING_EXIT_MS);
    }
    return () => {
      if (ringExitTimerRef.current !== null) {
        window.clearTimeout(ringExitTimerRef.current);
      }
    };
  }, [wantRadialRing, viewportWidth, ringMounted]);

  // 4. Keep OS window large enough while any exit animation is still finishing, then shrink cleanly
  useEffect(() => {
    if (showMainCard || cardMounted) {
      void syncWindowMode("expanded");
    } else if (wantStandaloneHist || histMounted) {
      void syncWindowMode("history");
    } else if (wantRadialRing || ringMounted) {
      void syncWindowMode("ring");
    } else {
      void syncWindowMode("orb");
    }
  }, [
    showMainCard,
    cardMounted,
    wantStandaloneHist,
    histMounted,
    wantRadialRing,
    ringMounted,
    syncWindowMode,
  ]);

  useEffect(() => {
    function handleWindowMouseMove(e: MouseEvent): void {
      // handleWindowMouseMove() tracks pointer direction so the golden Orb's eyes & smile look toward the user's cursor
      // Called from: window mousemove event listener inside OrbCompanion
      // Connects to: faceOffset transform style on .orb-face
      const el = orbRef.current;
      if (!el) {
        return;
      }
      const r = el.getBoundingClientRect();
      const dx = e.clientX - (r.left + r.width / 2);
      const dy = e.clientY - (r.top + r.height / 2);
      const dist = Math.hypot(dx, dy) || 1;
      const mag = Math.min(6.5, dist / 28);
      setFaceOffset({ x: (dx / dist) * mag, y: (dy / dist) * mag });
    }

    function handleEscapeKey(e: KeyboardEvent): void {
      // handleEscapeKey() steps cleanly back: History -> Tool Drawer -> Chat Box -> idle floating Orb
      // Called from: window keydown event listener inside OrbCompanion
      // Connects to: setHistOpen, setDrawer, setChatOpen, and triggerOrbBounce()
      if (e.key !== "Escape") {
        return;
      }
      if (histOpen) {
        setHistOpen(false);
      } else if (activeDrawer !== "none") {
        setDrawer("none");
      } else if (chatOpen) {
        triggerOrbBounce();
        setChatOpen(false);
      }
    }

    window.addEventListener("mousemove", handleWindowMouseMove);
    window.addEventListener("keydown", handleEscapeKey);
    return () => {
      window.removeEventListener("mousemove", handleWindowMouseMove);
      window.removeEventListener("keydown", handleEscapeKey);
    };
  }, [activeDrawer, histOpen, chatOpen, setDrawer]);

  function holdRingOpen(): void {
    // holdRingOpen() fans out the radial recent-chat arc and hover badges while hovering the Orb
    // Called from: onMouseEnter on Orb, radial ring, quick-new '+', and close '×' buttons
    // Connects to: ringOpen state and leaveTimerRef
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current);
      leaveTimerRef.current = null;
    }
    setRingOpen(true);
  }

  function scheduleRingClose(): void {
    // scheduleRingClose() schedules smooth fold-back of the radial arc 420ms after cursor leaves the Orb dock
    // Called from: onMouseLeave on Orb, radial ring, quick-new '+', and close '×' buttons
    // Connects to: ringOpen state
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current);
    }
    leaveTimerRef.current = window.setTimeout(() => {
      setRingOpen(false);
    }, 420);
  }

  function startThresholdWindowDrag(startX: number, startY: number): void {
    // startThresholdWindowDrag() initiates native OS window drag after pointer moves >= 5px (preserving clicks)
    // Called from: handleOrbPointerDown() and handleHeaderDrag()
    // Connects to: getCurrentWindow().startDragging()
    function onMove(ev: MouseEvent): void {
      // onMove() checks pointer delta and hands off dragging to the OS window manager
      // Called from: temporary window mousemove listener
      // Connects to: getCurrentWindow().startDragging()
      if (Math.hypot(ev.screenX - startX, ev.screenY - startY) >= 5) {
        cleanup();
        setRingOpen(false);
        void getCurrentWindow().startDragging();
      }
    }

    function cleanup(): void {
      // cleanup() removes temporary drag listeners when mouse button releases
      // Called from: onMove and window mouseup
      // Connects to: window event listeners
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", cleanup);
    }

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", cleanup);
  }

  function handleOrbPointerDown(e: ReactMouseEvent<HTMLButtonElement>): void {
    // handleOrbPointerDown() allows dragging the companion anywhere on screen by grabbing the Smiley Orb
    // Called from: Orb button onMouseDown
    // Connects to: startThresholdWindowDrag()
    if (e.button !== 0) {
      return;
    }
    startThresholdWindowDrag(e.screenX, e.screenY);
  }

  function handleHeaderDrag(e: ReactMouseEvent<HTMLElement>): void {
    // handleHeaderDrag() allows dragging the companion by its frosted glass header bar (ignoring button clicks)
    // Called from: Chat/Tool card header onMouseDown
    // Connects to: startThresholdWindowDrag()
    if (e.button !== 0) {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, textarea, a")) {
      return;
    }
    startThresholdWindowDrag(e.screenX, e.screenY);
  }

  function handleRingWheel(e: ReactWheelEvent<HTMLDivElement>): void {
    // handleRingWheel() rotates the 38-deg radial recent-chat arc on mouse wheel scroll
    // Called from: Orb dock container onWheel
    // Connects to: selIndex and selectChat()
    if (!ringExpanded || chats.length <= 1) {
      return;
    }
    const now = Date.now();
    if (now - lastWheelRef.current < 240) {
      wheelAccRef.current = 0;
      return;
    }
    wheelAccRef.current += e.deltaY;
    if (Math.abs(wheelAccRef.current) < 48) {
      return;
    }
    const dir = wheelAccRef.current > 0 ? 1 : -1;
    const nextIdx = (selIndex + dir + chats.length) % chats.length;
    wheelAccRef.current = 0;
    lastWheelRef.current = now;
    setSelIndex(nextIdx);
    void selectChat(chats[nextIdx].id);
  }

  function relativeRingOffset(index: number): number {
    // relativeRingOffset() computes circular slot offset from the active chat on the radial arc
    // Called from: radial slot render loop in OrbCompanion
    // Connects to: .orb-slot transform rotation math
    const n = chats.length;
    if (n === 0) {
      return 0;
    }
    const d = (((index - selIndex) % n) + n) % n;
    return d > n / 2 ? d - n : d;
  }

  async function handlePillClick(index: number, chatId: string): Promise<void> {
    // handlePillClick() opens/toggles Chat Box when clicking the lit active pill, or rotates another chat to active
    // Called from: radial .orb-pill button onClick
    // Connects to: selectChat(), setChatOpen(), and triggerOrbBounce()
    if (index === selIndex) {
      triggerOrbBounce();
      setDrawer("none");
      setHistOpen(false);
      setRingOpen(false);
      setChatOpen((prev) => !prev);
    } else {
      setSelIndex(index);
      await selectChat(chatId);
    }
  }

  async function handleHistorySearch(val: string): Promise<void> {
    // handleHistorySearch() runs live FTS5 search across persisted chats in app.db
    // Called from: History panel search input onChange
    // Connects to: useChatStore.refreshChatList()
    setHistQuery(val);
    await refreshChatList(val.trim() || undefined);
  }

  async function handleDeleteChatFromHistory(chatId: string): Promise<void> {
    // handleDeleteChatFromHistory() deletes a saved chat and seamlessly selects the next available conversation
    // Called from: Trash button inside the History drawer
    // Connects to: deleteChat() -> backend/src-tauri/src/commands/chat.rs
    await deleteChat(chatId);
    await refreshChatList(histQuery.trim() || undefined);
    const remaining = useChatStore.getState().chats;
    if (activeChatId === chatId) {
      if (remaining.length > 0) {
        await selectChat(remaining[0].id);
      } else {
        await startNewChat();
      }
    }
  }

  function renderHistoryListContent() {
    // renderHistoryListContent() renders the searchable, pinnable SQLite conversation list for both overlay and standalone History modes
    // Called from: Expanded History slide-over and standalone Right-Click History bubble
    // Connects to: startNewChat(), selectChat(), togglePinChat(), and handleDeleteChatFromHistory()
    return (
      <>
        <div className="flex items-center gap-2 border-b border-indigo-300/15 px-3 py-2.5">
          <button
            type="button"
            onClick={async () => {
              triggerOrbBounce();
              await startNewChat();
              setHistOpen(false);
              setDrawer("none");
              setChatOpen(true);
            }}
            title="Start a new chat"
            aria-label="Start new chat"
            className="flex h-7 items-center gap-1 rounded-full bg-indigo-500 px-2.5 text-[11px] font-semibold text-white shadow transition hover:bg-indigo-400"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>New</span>
          </button>

          <input
            type="text"
            value={histQuery}
            onChange={(e) => void handleHistorySearch(e.target.value)}
            placeholder="Search saved chats..."
            aria-label="Search chats"
            className="min-w-0 flex-1 rounded-full border border-indigo-300/20 bg-slate-950/65 px-3 py-1 text-xs text-slate-100 placeholder-slate-400 focus:border-indigo-400 focus:outline-none"
          />

          <button
            type="button"
            onClick={() => setHistOpen(false)}
            aria-label="Close history panel"
            title="Close history"
            className="rounded-full p-1 text-slate-400 hover:bg-white/10 hover:text-white"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="flex items-center justify-between px-3.5 py-1.5 text-[10.5px] font-medium text-indigo-200/65">
          <span>Saved conversations ({chats.length})</span>
          <span>Right-click Orb anytime</span>
        </div>

        <div className="flex-1 overflow-y-auto px-2.5 pb-2.5 space-y-1.5">
          {chats.map((c, idx) => (
            <div
              key={c.id}
              className={`flex items-center justify-between gap-1.5 rounded-xl border px-2.5 py-2 text-xs transition ${
                c.id === activeChatId
                  ? "border-indigo-400/70 bg-indigo-500/20 shadow-sm"
                  : "border-indigo-300/10 bg-white/[0.03] hover:border-indigo-300/30 hover:bg-white/[0.07]"
              }`}
            >
              <button
                type="button"
                onClick={async () => {
                  triggerOrbBounce();
                  setSelIndex(idx);
                  await selectChat(c.id);
                  setHistOpen(false);
                  setDrawer("none");
                  setChatOpen(true);
                }}
                className="min-w-0 flex-1 text-left"
              >
                <div className="truncate font-medium text-slate-100">{c.title}</div>
                <div className="mt-0.5 flex items-center gap-1.5 text-[10px] text-slate-400">
                  <span>{c.laneTaint === "local_touched" ? "🔒 Local-touched" : "✨ Clean lane"}</span>
                  {c.isPinned && <span className="text-amber-300">• Pinned</span>}
                </div>
              </button>

              <button
                type="button"
                onClick={async () => {
                  await togglePinChat(c.id, !c.isPinned);
                  await refreshChatList(histQuery.trim() || undefined);
                }}
                aria-label="Pin chat"
                title={c.isPinned ? "Unpin chat" : "Pin chat"}
                className={`rounded-lg p-1.5 transition hover:bg-white/10 ${
                  c.isPinned ? "text-amber-300" : "text-slate-400"
                }`}
              >
                <Pin className="h-3 w-3" />
              </button>

              <button
                type="button"
                onClick={() => void handleDeleteChatFromHistory(c.id)}
                aria-label="Delete chat"
                title="Delete chat"
                className="rounded-lg p-1.5 text-slate-400 transition hover:bg-rose-500/20 hover:text-rose-300"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            </div>
          ))}
        </div>
      </>
    );
  }

  const activeChatTitle = chats[selIndex]?.title ?? "GeneralBot";
  const isIdleMinimized = !showMainCard && !cardMounted && !histOpen && !histMounted && !ringOpen;
  const activeTabKey = histOpen ? "history" : activeDrawer;

  return (
    <div
      className="relative h-full w-full select-none overflow-hidden bg-transparent"
      onWheel={handleRingWheel}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          collapseToOrb();
        }
      }}
    >
      {/* Fluid, Clip-Proof Frosted-Glass Chat & Tools Card with choreographed spring enter/exit */}
      {cardMounted && (
        <section
          aria-label="GeneralBot Companion"
          className={`orb-glass-chat absolute left-3.5 right-[98px] top-3.5 bottom-[84px] z-30 flex min-w-0 flex-col overflow-hidden text-slate-100 ${
            cardVisible ? "is-open" : showMainCard ? "" : "is-closing"
          }`}
        >
          {/* Draggable Top Header Bar */}
          <header
            onMouseDown={handleHeaderDrag}
            className="flex cursor-grab items-center justify-between gap-2 border-b border-indigo-300/15 bg-white/[0.03] px-3.5 py-2.5 active:cursor-grabbing"
          >
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-1.5">
                <span className="truncate text-xs font-semibold text-slate-100">
                  {activeChatTitle}
                </span>
              </div>
              <button
                type="button"
                onClick={() => setDrawer("models")}
                title="Click to inspect local AI & Web summarizer status"
                className="mt-0.5 inline-flex max-w-full items-center gap-1.5 rounded-full text-[10px] text-indigo-200/75 transition hover:text-amber-200"
              >
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    localRuntimeOnline ? "bg-emerald-400" : "bg-amber-400"
                  }`}
                />
                <span className="truncate">
                  {localRuntimeOnline
                    ? `🔒 ${activeLocalModel}`
                    : "⚡ Instant File Find ready (Ollama offline)"}{" "}
                  • Web: {webSummarizer === "gemini" ? "Gemini" : "Local"}
                </span>
              </button>
            </div>

            <div className="flex shrink-0 items-center gap-1">
              <button
                type="button"
                onClick={async () => {
                  await startNewChat();
                  setHistOpen(false);
                  setDrawer("none");
                  setChatOpen(true);
                }}
                title="New Chat"
                aria-label="Start new chat"
                className="flex h-7 items-center gap-1 rounded-full border border-indigo-400/30 bg-indigo-500/20 px-2.5 text-[11px] font-medium text-indigo-100 transition hover:bg-indigo-500 hover:text-white"
              >
                <Plus className="h-3 w-3" />
                <span>New</span>
              </button>

              <button
                type="button"
                onClick={() => setHistOpen((h) => !h)}
                title="Saved Chats (or Right-click Orb)"
                aria-label="Toggle saved chat history"
                className={`flex h-7 items-center gap-1 rounded-full px-2 text-[11px] transition ${
                  histOpen
                    ? "bg-amber-400/20 text-amber-200 ring-1 ring-amber-300/40"
                    : "text-slate-300 hover:bg-white/10 hover:text-white"
                }`}
              >
                <History className="h-3.5 w-3.5" />
                <span className="text-[10px] font-semibold">{chats.length}</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  triggerOrbBounce();
                  setHistOpen(false);
                  setDrawer("none");
                  setChatOpen(false);
                }}
                title="Minimize to floating Smiley Orb (Esc)"
                aria-label="Minimize to floating Orb"
                className="flex h-7 w-7 items-center justify-center rounded-full text-slate-300 transition hover:bg-white/10 hover:text-white"
              >
                <Minus className="h-3.5 w-3.5" />
              </button>
            </div>
          </header>

          {/* Interactive Mode & Tool Navigation Pill Strip */}
          <nav
            aria-label="Companion modes"
            className="flex items-center gap-1 border-b border-indigo-300/10 bg-black/20 px-2.5 py-1.5"
          >
            {NAV_TABS.map((tab) => {
              const isActive = !histOpen && activeDrawer === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  title={tab.title}
                  onClick={() => {
                    setHistOpen(false);
                    if (tab.id === "none") {
                      setDrawer("none");
                      setChatOpen(true);
                    } else {
                      setDrawer(tab.id);
                    }
                  }}
                  className={`flex flex-1 items-center justify-center gap-1 rounded-full px-2 py-1 text-[10.5px] font-medium transition-all duration-200 ${
                    isActive
                      ? "bg-indigo-500/90 text-white shadow-sm"
                      : "text-slate-300 hover:bg-white/[0.07] hover:text-white"
                  }`}
                >
                  {tab.id === "none" && <MessageSquare className="h-3 w-3" />}
                  {tab.id === "find" && <FolderSearch className="h-3 w-3 text-amber-300" />}
                  {tab.id === "guardrails" && <ShieldAlert className="h-3 w-3 text-amber-300" />}
                  {tab.id === "privacy" && <Shield className="h-3 w-3 text-emerald-300" />}
                  {tab.id === "models" && <Cpu className="h-3 w-3 text-sky-300" />}
                  {tab.id === "settings" && <Settings className="h-3 w-3" />}
                  <span>{tab.label}</span>
                </button>
              );
            })}
          </nav>

          {/* Animated Tab Body: History Overlay OR Active Feature Drawer OR Live Two-Lane Chat */}
          <div
            key={activeTabKey}
            className="orb-tab-panel relative flex min-h-0 flex-1 flex-col overflow-hidden"
          >
            {histOpen ? (
              <div className="flex h-full flex-col">{renderHistoryListContent()}</div>
            ) : (
              <>
                {activeDrawer === "find" && <FindModePanel />}
                {activeDrawer === "privacy" && <PrivacyDashboard />}
                {activeDrawer === "guardrails" && <GuardrailsManager />}
                {activeDrawer === "models" && <ModelManager />}
                {activeDrawer === "memories" && <MemoryDrawer />}
                {activeDrawer === "audit" && <AuditLogDrawer />}
                {activeDrawer === "settings" && <SettingsModal />}

                {activeDrawer === "none" && (
                  <>
                    <MessageList />
                    <Composer />
                  </>
                )}
              </>
            )}
          </div>
        </section>
      )}

      {/* Standalone Right-Click Frosted History Popover (when Chat Box is minimized) */}
      {histMounted && (
        <aside
          aria-label="Saved Chat History"
          className={`orb-glass-hist absolute left-3.5 right-[92px] top-3.5 bottom-[88px] z-40 flex min-w-0 flex-col overflow-hidden text-slate-100 ${
            histVisible ? "is-open" : wantStandaloneHist ? "" : "is-closing"
          }`}
        >
          {renderHistoryListContent()}
        </aside>
      )}

      {/* Bottom-Right Anchored Expressive Golden Smiley Orb + Radial Recent-Chats Arc */}
      <div
        className={`orb-dock absolute right-[60px] bottom-[60px] h-0 w-0 ${
          ringOpen ? "open" : ""
        } ${showMainCard ? "chatting" : ""} ${isStreaming ? "thinking" : ""} ${
          isIdleMinimized ? "idle" : ""
        }`}
      >
        {/* 38-deg Staggered Radial Recent-Chats Arc (fans out & folds back smoothly) */}
        {ringMounted && (
          <div onMouseEnter={holdRingOpen} onMouseLeave={scheduleRingClose}>
            {chats.map((c, idx) => {
              const d = relativeRingOffset(idx);
              const inArc = d >= 0 && d <= 2;
              const visible = ringExpanded && inArc;
              const angle = 180 + RING_STEP_DEG * d;
              const transform = visible
                ? `rotate(${angle}deg) translateX(${RING_RADIUS}px) rotate(${-angle}deg)`
                : `rotate(${angle}deg) translateX(0px) rotate(${-angle}deg)`;
              const opacity = visible ? [1, 0.78, 0.48][d] : 0;
              const delayMs = visible ? d * 55 : (2 - Math.min(2, Math.max(0, d))) * 35;

              return (
                <div
                  key={c.id}
                  className={`orb-slot ${visible ? "show" : ""} ${d === 0 ? "active" : ""}`}
                  style={{
                    transform,
                    opacity,
                    filter: d === 2 && visible ? "blur(0.4px)" : "none",
                    transitionDelay: `${delayMs}ms`,
                  }}
                >
                  <button
                    type="button"
                    tabIndex={visible ? 0 : -1}
                    onClick={() => void handlePillClick(idx, c.id)}
                    className="orb-pill"
                  >
                    <i className="orb-pill-dot" />
                    <span className="truncate">{c.title}</span>
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {/* Hover-revealed Quick '+' New Chat Badge */}
        <button
          type="button"
          className="orb-quick-new"
          aria-label="Start a new chat"
          title="New Chat"
          onMouseEnter={holdRingOpen}
          onMouseLeave={scheduleRingClose}
          onClick={async (e) => {
            e.stopPropagation();
            triggerOrbBounce();
            await startNewChat();
            setHistOpen(false);
            setRingOpen(false);
            setDrawer("none");
            setChatOpen(true);
          }}
        >
          +
        </button>

        {/* Expressive Golden Smiley Orb Button */}
        <button
          ref={orbRef}
          type="button"
          className={`orb-btn ${orbBouncing ? "bouncing" : ""}`}
          title="Click to toggle chat • Hover & scroll for recent chats • Right-click for history • Drag to move"
          aria-label="GeneralBot Orb companion. Click to toggle chat, hover for recent chats, right-click for history, drag to move."
          onMouseEnter={holdRingOpen}
          onMouseLeave={scheduleRingClose}
          onFocus={holdRingOpen}
          onMouseDown={handleOrbPointerDown}
          onClick={() => {
            triggerOrbBounce();
            if (activeDrawer !== "none") {
              setDrawer("none");
              setChatOpen(true);
            } else {
              setHistOpen(false);
              setRingOpen(false);
              setChatOpen((prev) => !prev);
            }
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            triggerOrbBounce();
            setHistOpen((prev) => !prev);
          }}
        >
          <div
            className="orb-face"
            style={{ transform: `translate(${faceOffset.x}px, ${faceOffset.y}px)` }}
          >
            <i className="orb-eye left" />
            <i className="orb-eye right" />
            <i className="orb-cheek left" />
            <i className="orb-cheek right" />
            <i className="orb-smile" />
          </div>
        </button>

        {/* Hover-revealed Red Close Badge (CleanQuit) */}
        <button
          type="button"
          className="orb-close-x"
          aria-label="Close and quit GeneralBot"
          title="Quit GeneralBot"
          onMouseEnter={holdRingOpen}
          onMouseLeave={scheduleRingClose}
          onClick={(e) => {
            e.stopPropagation();
            void quitApplication();
          }}
        >
          ×
        </button>
      </div>
    </div>
  );
}
