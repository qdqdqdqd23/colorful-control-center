import * as RadixTooltip from "@radix-ui/react-tooltip";
import { useCallback, useContext, useEffect, useRef, useState, type ReactElement, type ReactNode, type RefObject } from "react";
import { WorkspaceActivity } from "./Dialog";
import { useWindowActivity } from "../app/useWindowActivity";

export function TooltipProvider({ children }: { children: ReactNode }) {
  return <RadixTooltip.Provider delayDuration={150} disableHoverableContent>{children}</RadixTooltip.Provider>;
}

interface TooltipProps {
  content?: string;
  side?: RadixTooltip.TooltipContentProps["side"];
  open?: boolean;
  children: ReactElement;
}

function TooltipLayer({ content, side, anchor }: Pick<TooltipProps, "content" | "side"> & { anchor: RefObject<Element | null> }) {
  const [portal, setPortal] = useState<{ container: HTMLElement | null } | null>(null);
  const visible = useWindowActivity();
  useEffect(() => {
    if (!visible) return;
    // Mount Radix's scroll listener after any scrolling caused by focus.
    const frame = requestAnimationFrame(() => {
      // Modal dialogs and popovers render above the body, including body portals.
      setPortal({ container: anchor.current?.closest<HTMLElement>("dialog[open], :popover-open") ?? null });
    });
    return () => cancelAnimationFrame(frame);
  }, [anchor, visible]);

  return visible && portal && <RadixTooltip.Portal container={portal.container}>
    <RadixTooltip.Content className="ccc-tooltip" side={side} sideOffset={6} collisionPadding={8}>
      {content}
    </RadixTooltip.Content>
  </RadixTooltip.Portal>;
}

export function Tooltip({ content, side = "top", open: controlledOpen, children }: TooltipProps) {
  const available = useContext(WorkspaceActivity) && Boolean(content);
  const anchor = useRef<Element | null>(null);
  const setAnchor = useCallback((node: Element | null) => { anchor.current = node; }, []);
  const [visible, setVisible] = useState(false);
  const open = available && (controlledOpen ?? visible);

  useEffect(() => {
    if (!visible) return;
    const dismiss = () => setVisible(false);
    if (!available) { dismiss(); return; }
    window.addEventListener("blur", dismiss);
    return () => window.removeEventListener("blur", dismiss);
  }, [available, visible]);

  return <RadixTooltip.Root open={open}
    onOpenChange={controlledOpen === undefined ? requested => setVisible(requested && available) : undefined}>
    <RadixTooltip.Trigger asChild ref={setAnchor}>{children}</RadixTooltip.Trigger>
    {open && <TooltipLayer content={content} side={side} anchor={anchor} />}
  </RadixTooltip.Root>;
}
