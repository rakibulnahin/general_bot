// ============================================================================
// FILE SUMMARY: Clean Fixed-Canvas Golden Smiley `OrbCompanion` Shell.
// Because the OS transparent window stays fixed at 540x600 while Rust's
// `spawn_orb_cursor_supervisor` manages native click-through hit regions, the
// Smiley Orb never jumps or shakes on hover, drag, open, or close, and all
// transitions run as pure reversible 60fps CSS GPU animations.
// CONNECTIONS:
//   - Rendered by: frontend/src/app/App.tsx.
//   - Listens to: Rust events `orb-hover`, `orb-look`, and `orb-shell-command`
//     emitted by backend/src-tauri/src/lib.rs.
//   - Connects to: useAppStore, useChatStore, useRuntimeStore, MessageList,
//     Composer, and all tool drawers (FindModePanel, PrivacyDashboard,
//     GuardrailsManager, ModelManager, MemoryDrawer, AuditLogDrawer, SettingsModal).
// ============================================================================

import { listen } from "@tauri-apps/api/event";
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
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type WheelEvent as ReactWheelEvent,
} from "react";
import {
  deleteChat,
  isNativeDialogOpen,
  togglePinChat,
} from "../../shared/lib/tauriClient";
import { Composer } from "../chat/Composer";
import { MessageList } from "../chat/MessageList";
import { useChatStore } from "../chat/useChatStore";
import { GuardrailsManager } from "../guardrails/GuardrailsManager";
import { AuditLogDrawer } from "../memory-audit/AuditLogDrawer";
import { MemoryDrawer } from "../memory-audit/MemoryDrawer";
import { ModelManager } from "../models/ModelManager";
import { useRuntimeStore } from "../ollama-setup/useRuntimeStore";
import { PrivacyDashboard } from "../privacy/PrivacyDashboard";
import { FindModePanel } from "../search-citations/FindModePanel";
import { SettingsModal } from "../settings/SettingsModal";
import { useAppStore, type ActiveDrawer, type OrbVisualMode } from "./useAppStore";

const RING_RADIUS = 122;
const RING_STEP_DEG = 38;

const NAV_TABS: Array<{
  id: ActiveDrawer;
  label: string;
  title: string;
}> = [
  { id: "none", label: "Chat", title: "Active Chat Conversation" },
  { id: "find", label: "Files", title: "Private On-Device File & Folder Search" },
  { id: "guardrails", label: "Rules", title: "Global & Per-Chat Folder Guardrails" },
  { id: "privacy", label: "Privacy", title: "Two-Lane Privacy & Outbound Egress Log" },
  { id: "models", label: "AI", title: "Local & Cloud AI Models & API Keys" },
  { id: "settings", label: "Setup", title: "Watched Folders, Web Provider & Backup" },
];

export function OrbCompanion() {
  // OrbCompanion() renders the stationary Smiley Orb, staggered radial chat arc, frosted Chat/Tools card, and History popover
  // Called from: frontend/src/app/App.tsx
  // Connects to: useAppStore, useChatStore, Tauri window drag, and all backend-wired feature drawers
  const {
    activeDrawer,
    activeLocalModel,
    localRuntimeOnline,
    activeSummarizerLabel,
    setDrawer,
    syncWindowMode,
    quitApplication,
  } = useAppStore();
  const runtimeSnapshot = useRuntimeStore((s) => s.snapshot);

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

  const [hovered, setHovered] = useState(false);
  const [chatOpen, setChatOpen] = useState(true);
  const [histOpen, setHistOpen] = useState(false);
  const [selIndex, setSelIndex] = useState(0);
  const [histQuery, setHistQuery] = useState("");
  const [faceOffset, setFaceOffset] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [orbBouncing, setOrbBouncing] = useState(false);

  const leaveTimerRef = useRef<number | null>(null);
  const bounceTimerRef = useRef<number | null>(null);
  const pointerDownRef = useRef(false);
  const didDragRef = useRef(false);
  const wheelAccRef = useRef(0);
  const lastWheelRef = useRef(0);

  const hasBlockingModal = Boolean(pendingPermission) || Boolean(pendingQueryPreview);
  const showMainCard = chatOpen || activeDrawer !== "none" || hasBlockingModal;
  const showStandaloneHist = !showMainCard && histOpen;
  const showRadialRing = !showMainCard && !histOpen && hovered;

  const triggerOrbBounce = useCallback((): void => {
    // triggerOrbBounce() plays a brief tactile jelly-squish on the Smiley Orb when opening or minimizing panels
    // Called from: Orb click, radial pill click, minimize button, outside-click collapse, and Escape handler
    // Connects to: .orb-btn.bouncing keyframe in frontend/src/shared/styles/globals.css
    if (bounceTimerRef.current !== null) {
      window.clearTimeout(bounceTimerRef.current);
    }
    setOrbBouncing(false);
    window.requestAnimationFrame(() => {
      setOrbBouncing(true);
      bounceTimerRef.current = window.setTimeout(() => {
        setOrbBouncing(false);
      }, 390);
    });
  }, []);

  const holdHoverOpen = useCallback((): void => {
    // holdHoverOpen() activates the Orb hover smile, '+' / '×' badges, and radial arc (when minimized)
    // Called from: Rust 'orb-hover' event and DOM mouseenter handlers
    // Connects to: hovered state and leaveTimerRef
    if (pointerDownRef.current) {
      return;
    }
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current);
      leaveTimerRef.current = null;
    }
    setHovered(true);
  }, []);

  const scheduleHoverClose = useCallback((): void => {
    // scheduleHoverClose() folds the radial arc smoothly 320ms after the cursor leaves the Orb/ring area
    // Called from: Rust 'orb-hover' event and DOM mouseleave handlers
    // Connects to: hovered state
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current);
    }
    leaveTimerRef.current = window.setTimeout(() => {
      setHovered(false);
    }, 320);
  }, []);

  const collapseToOrb = useCallback((): void => {
    // collapseToOrb() folds Chat, History, Tool Drawers, and Radial Ring smoothly back into the Smiley Orb
    // Called from: window focus-loss listener, backdrop click, Escape key, and tray collapse event
    // Connects to: setChatOpen, setHistOpen, setHovered, setDrawer, and triggerOrbBounce()
    if (hasBlockingModal || isNativeDialogOpen() || pointerDownRef.current) {
      return;
    }
    if (chatOpen || histOpen || activeDrawer !== "none") {
      triggerOrbBounce();
      setHistOpen(false);
      setHovered(false);
      setDrawer("none");
      setChatOpen(false);
    }
  }, [hasBlockingModal, chatOpen, histOpen, activeDrawer, setDrawer, triggerOrbBounce]);

  // Sync active hit-testing mode to Rust (no OS window resize ever occurs!)
  useEffect(() => {
    const nextMode: OrbVisualMode = hasBlockingModal
      ? "modal"
      : showMainCard
      ? "expanded"
      : showStandaloneHist
      ? "history"
      : showRadialRing
      ? "ring"
      : "orb";
    void syncWindowMode(nextMode);
  }, [
    hasBlockingModal,
    showMainCard,
    showStandaloneHist,
    showRadialRing,
    syncWindowMode,
  ]);

  // Keep radial slot selection aligned with activeChatId
  useEffect(() => {
    if (!activeChatId || chats.length === 0) {
      return;
    }
    const idx = chats.findIndex((c) => c.id === activeChatId);
    if (idx >= 0) {
      setSelIndex(idx);
    }
  }, [activeChatId, chats]);

  // Subscribe once to Rust's 30Hz native hover, cursor eye-tracking, and tray/shortcut commands
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    void listen<boolean>("orb-hover", (ev) => {
      if (disposed || pointerDownRef.current) {
        return;
      }
      if (ev.payload) {
        holdHoverOpen();
      } else {
        scheduleHoverClose();
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisteners.push(fn);
    });

    void listen<{ x: number; y: number }>("orb-look", (ev) => {
      if (!disposed && !pointerDownRef.current) {
        setFaceOffset({ x: ev.payload.x, y: ev.payload.y });
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisteners.push(fn);
    });

    void listen<string>("orb-shell-command", (ev) => {
      if (disposed) {
        return;
      }
      if (ev.payload === "open") {
        triggerOrbBounce();
        setHistOpen(false);
        setChatOpen(true);
      } else if (ev.payload === "collapse") {
        triggerOrbBounce();
        setHistOpen(false);
        setHovered(false);
        setDrawer("none");
        setChatOpen(false);
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisteners.push(fn);
    });

    return () => {
      disposed = true;
      for (const fn of unlisteners) {
        fn();
      }
    };
  }, [holdHoverOpen, scheduleHoverClose, setDrawer, triggerOrbBounce]);

  // Collapse to Smiley Orb on outside click (OS window blur) and step back on Escape
  useEffect(() => {
    let disposed = false;
    let unlistenFocus: (() => void) | null = null;

    function handleBlur(): void {
      // handleBlur() minimizes panels to the Smiley Orb when the user clicks into another app or the desktop
      // Called from: Tauri onFocusChanged(false) and window 'blur' event
      // Connects to: collapseToOrb()
      collapseToOrb();
    }

    function handleKeyDown(e: KeyboardEvent): void {
      // handleKeyDown() steps cleanly back on Escape: History -> Drawer -> Chat -> Smiley Orb
      // Called from: window keydown listener
      // Connects to: setHistOpen, setDrawer, and collapseToOrb()
      if (e.key !== "Escape") {
        return;
      }
      if (histOpen) {
        setHistOpen(false);
      } else if (activeDrawer !== "none") {
        setDrawer("none");
      } else if (chatOpen) {
        collapseToOrb();
      }
    }

    void getCurrentWindow()
      .onFocusChanged(({ payload: focused }) => {
        if (!focused && !disposed) {
          handleBlur();
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlistenFocus = fn;
      })
      .catch(() => {});

    window.addEventListener("blur", handleBlur);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      disposed = true;
      window.removeEventListener("blur", handleBlur);
      window.removeEventListener("keydown", handleKeyDown);
      if (unlistenFocus) {
        unlistenFocus();
      }
    };
  }, [collapseToOrb, histOpen, activeDrawer, chatOpen, setDrawer]);

  function beginThresholdDrag(startX: number, startY: number): void {
    // beginThresholdDrag() hands off smooth native OS dragging once pointer moves >= 5px while suppressing post-drag clicks
    // Called from: handleOrbMouseDown() and handleHeaderMouseDown()
    // Connects to: getCurrentWindow().startDragging()
    pointerDownRef.current = true;
    didDragRef.current = false;

    function onMove(ev: MouseEvent): void {
      // onMove() checks screen-space movement threshold and starts OS window drag
      // Called from: temporary window mousemove listener
      // Connects to: getCurrentWindow().startDragging()
      if (Math.hypot(ev.screenX - startX, ev.screenY - startY) >= 5) {
        didDragRef.current = true;
        finishListeners(true);
        setHovered(false);
        void getCurrentWindow().startDragging();
      }
    }

    function finishListeners(wasDragged: boolean): void {
      // finishListeners() cleans up temporary mousemove/mouseup listeners after click or drag handoff
      // Called from: onMove and onUp
      // Connects to: window event listeners and pointerDownRef
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      if (wasDragged) {
        window.setTimeout(() => {
          pointerDownRef.current = false;
        }, 200);
      } else {
        pointerDownRef.current = false;
      }
    }

    function onUp(): void {
      // onUp() releases pointer-down state when user clicked without dragging
      // Called from: temporary window mouseup listener
      // Connects to: finishListeners()
      finishListeners(false);
    }

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  function handleOrbMouseDown(e: ReactMouseEvent<HTMLButtonElement>): void {
    // handleOrbMouseDown() starts drag detection when pressing the left mouse button on the Smiley Orb
    // Called from: Smiley Orb button onMouseDown
    // Connects to: beginThresholdDrag()
    if (e.button !== 0) {
      return;
    }
    beginThresholdDrag(e.screenX, e.screenY);
  }

  function handleHeaderMouseDown(e: ReactMouseEvent<HTMLElement>): void {
    // handleHeaderMouseDown() lets users drag the companion by empty space on the frosted header bar
    // Called from: Main card header onMouseDown
    // Connects to: beginThresholdDrag()
    if (e.button !== 0) {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, textarea, a")) {
      return;
    }
    beginThresholdDrag(e.screenX, e.screenY);
  }

  function handleRingWheel(e: ReactWheelEvent<HTMLDivElement>): void {
    // handleRingWheel() rotates the 38-deg radial recent-chat arc on mouse-wheel scroll
    // Called from: root container onWheel
    // Connects to: selIndex and selectChat()
    if (!showRadialRing || chats.length <= 1) {
      return;
    }
    const now = Date.now();
    if (now - lastWheelRef.current < 220) {
      wheelAccRef.current = 0;
      return;
    }
    wheelAccRef.current += e.deltaY;
    if (Math.abs(wheelAccRef.current) < 45) {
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
    // relativeRingOffset() computes shortest circular slot offset from the active chat on the radial arc
    // Called from: radial chat pills render loop
    // Connects to: .orb-slot rotation angle calculation
    const n = chats.length;
    if (n === 0) {
      return 0;
    }
    const d = (((index - selIndex) % n) + n) % n;
    return d > n / 2 ? d - n : d;
  }

  async function handlePillClick(index: number, chatId: string): Promise<void> {
    // handlePillClick() opens the Chat Box when clicking the lit active pill, or rotates another pill to front
    // Called from: radial .orb-pill button onClick
    // Connects to: selectChat(), setChatOpen(), and triggerOrbBounce()
    if (index === selIndex) {
      triggerOrbBounce();
      setDrawer("none");
      setHistOpen(false);
      setChatOpen(true);
    } else {
      setSelIndex(index);
      await selectChat(chatId);
    }
  }

  async function handleHistorySearch(val: string): Promise<void> {
    // handleHistorySearch() runs live FTS5 search across persisted chats in app.db
    // Called from: History search input onChange
    // Connects to: useChatStore.refreshChatList()
    setHistQuery(val);
    await refreshChatList(val.trim() || undefined);
  }

  async function handleDeleteChatFromHistory(chatId: string): Promise<void> {
    // handleDeleteChatFromHistory() deletes a saved chat and selects the next remaining conversation
    // Called from: Trash icon inside the History list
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
    // renderHistoryListContent() renders the searchable, pinnable SQLite conversation list
    // Called from: in-card History view and standalone Right-Click History popover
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
                  <span>
                    {c.laneTaint === "local_touched" ? "🔒 Local-touched" : "✨ Clean lane"}
                  </span>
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
  const isIdleMinimized = !showMainCard && !showStandaloneHist && !hovered;
  const activeTabKey = histOpen ? "history" : activeDrawer;
  const localPowerOnline = runtimeSnapshot
    ? runtimeSnapshot.setupCompleted && runtimeSnapshot.globalLocalAiActive
    : localRuntimeOnline;
  const localHeaderStatus = runtimeSnapshot
    ? !runtimeSnapshot.setupCompleted
      ? "Setup Needed"
      : runtimeSnapshot.globalLocalAiActive
      ? runtimeSnapshot.activeLocalModel
      : "Stopped"
    : localRuntimeOnline
    ? activeLocalModel
    : "Stopped";
  const apiHeaderStatus = runtimeSnapshot
    ? runtimeSnapshot.globalCloudAiActive
      ? runtimeSnapshot.activeCloudLabel || activeSummarizerLabel
      : "Stopped"
    : activeSummarizerLabel;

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
      {/* Frosted-Glass Chat & Tools Card (pure CSS GPU bloom out of / fold into the Orb) */}
      <section
        aria-label="GeneralBot Companion"
        aria-hidden={!showMainCard}
        className={`orb-glass-chat absolute left-3.5 right-[94px] top-3.5 bottom-[82px] z-30 flex min-w-0 flex-col overflow-hidden text-slate-100 ${
          showMainCard ? "is-open" : ""
        }`}
      >
        <header
          onMouseDown={handleHeaderMouseDown}
          className="flex cursor-grab items-center justify-between gap-2 border-b border-indigo-300/15 bg-white/[0.03] px-3.5 py-2.5 active:cursor-grabbing"
        >
          <div className="min-w-0 flex-1">
            <div className="truncate text-xs font-semibold text-slate-100">
              {activeChatTitle}
            </div>
            <button
              type="button"
              onClick={() => setDrawer("models")}
              title="Inspect Global Local & API AI Start/Stop Controls"
              className="mt-0.5 inline-flex max-w-full items-center gap-1.5 rounded-full text-[10px] text-indigo-200/75 transition hover:text-amber-200"
            >
              <span
                className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                  localPowerOnline ? "bg-emerald-400" : "bg-amber-400"
                }`}
              />
              <span className="truncate">
                🔒 Local: {localHeaderStatus} • API: {apiHeaderStatus}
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
              onClick={collapseToOrb}
              title="Minimize to Smiley Orb (Esc)"
              aria-label="Minimize to Smiley Orb"
              className="flex h-7 w-7 items-center justify-center rounded-full text-slate-300 transition hover:bg-white/10 hover:text-white"
            >
              <Minus className="h-3.5 w-3.5" />
            </button>
          </div>
        </header>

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

      {/* Standalone Right-Click Frosted History Popover (when Chat Box is minimized) */}
      <aside
        aria-label="Saved Chat History"
        aria-hidden={!showStandaloneHist}
        className={`orb-glass-hist absolute left-[172px] right-[88px] top-[114px] bottom-[82px] z-40 flex min-w-0 flex-col overflow-hidden text-slate-100 ${
          showStandaloneHist ? "is-open" : ""
        }`}
      >
        {renderHistoryListContent()}
      </aside>

      {/* Stationary Bottom-Right Golden Smiley Orb + 38-deg Radial Recent-Chats Arc */}
      <div
        className={`orb-dock absolute right-[58px] bottom-[58px] h-0 w-0 ${
          hovered ? "open" : ""
        } ${showMainCard ? "chatting" : ""} ${isStreaming ? "thinking" : ""} ${
          isIdleMinimized ? "idle" : ""
        }`}
      >
        {/* Staggered 38-deg Radial Recent-Chats Arc */}
        <div onMouseEnter={holdHoverOpen} onMouseLeave={scheduleHoverClose}>
          {chats.map((c, idx) => {
            const d = relativeRingOffset(idx);
            const visible = showRadialRing && d >= 0 && d <= 2;
            const angle = 180 + RING_STEP_DEG * d;
            const transform = visible
              ? `rotate(${angle}deg) translateX(${RING_RADIUS}px) rotate(${-angle}deg)`
              : `rotate(${angle}deg) translateX(0px) rotate(${-angle}deg)`;
            const opacity = visible ? [1, 0.78, 0.48][d] : 0;
            const delayMs = visible ? d * 50 : (2 - Math.min(2, Math.max(0, d))) * 30;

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

        {/* Hover-revealed Quick '+' New Chat Badge */}
        <button
          type="button"
          className="orb-quick-new"
          aria-label="Start a new chat"
          title="New Chat"
          onMouseEnter={holdHoverOpen}
          onMouseLeave={scheduleHoverClose}
          onClick={async (e) => {
            e.stopPropagation();
            triggerOrbBounce();
            await startNewChat();
            setHistOpen(false);
            setDrawer("none");
            setChatOpen(true);
          }}
        >
          +
        </button>

        {/* Stationary Expressive Golden Smiley Orb Button */}
        <button
          type="button"
          className={`orb-btn ${orbBouncing ? "bouncing" : ""}`}
          title="Click to toggle chat • Hover & scroll for recent chats • Right-click for history • Drag to move"
          aria-label="GeneralBot Orb companion. Click to toggle chat, hover for recent chats, right-click for history, drag to move."
          onMouseEnter={holdHoverOpen}
          onMouseLeave={scheduleHoverClose}
          onFocus={holdHoverOpen}
          onMouseDown={handleOrbMouseDown}
          onClick={() => {
            if (didDragRef.current) {
              didDragRef.current = false;
              return;
            }
            triggerOrbBounce();
            if (activeDrawer !== "none") {
              setDrawer("none");
              setChatOpen(true);
            } else {
              setHistOpen(false);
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
          onMouseEnter={holdHoverOpen}
          onMouseLeave={scheduleHoverClose}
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
