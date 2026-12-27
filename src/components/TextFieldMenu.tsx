import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ClipboardPaste, Copy, Scissors, TextSelect } from "lucide-react";

import type { Dictionary } from "@/lib/i18n";

type TextField = HTMLInputElement | HTMLTextAreaElement;

interface OpenMenu {
  field: TextField;
  x: number;
  y: number;
}

function textFieldAt(target: EventTarget | null): TextField | null {
  if (target instanceof HTMLTextAreaElement) return target;
  if (target instanceof HTMLInputElement && !/^(checkbox|radio|file|button)$/.test(target.type)) {
    return target;
  }
  return null;
}

/**
 * The launcher's own right-click menu for text fields. Everywhere else a right click does nothing:
 * the browser menu (Back, Refresh, Print, ...) does not belong in the launcher.
 */
export function TextFieldMenu({ dict }: { dict: Dictionary }) {
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onContextMenu = (e: MouseEvent) => {
      e.preventDefault();
      const field = textFieldAt(e.target);
      setMenu(field && !field.disabled ? { field, x: e.clientX, y: e.clientY } : null);
    };
    window.addEventListener("contextmenu", onContextMenu);
    return () => window.removeEventListener("contextmenu", onContextMenu);
  }, []);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onPointerDown = (e: PointerEvent) => {
      if (!boxRef.current?.contains(e.target as Node)) close();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // Closes only the menu, not the dialog below it.
        e.preventDefault();
        e.stopPropagation();
      }
      close();
    };
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("wheel", close, { passive: true });
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("wheel", close);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
    };
  }, [menu]);

  // Keep the whole menu inside the window.
  useLayoutEffect(() => {
    const box = boxRef.current;
    if (!menu || !box) return;
    box.style.left = `${Math.max(8, Math.min(menu.x, window.innerWidth - box.offsetWidth - 8))}px`;
    box.style.top = `${Math.max(8, Math.min(menu.y, window.innerHeight - box.offsetHeight - 8))}px`;
  }, [menu]);

  if (!menu) return null;

  const { field } = menu;
  // Number fields do not report a selection; copying the whole value is what is meant there.
  const selected =
    field.type === "number"
      ? field.value !== ""
      : (field.selectionStart ?? 0) !== (field.selectionEnd ?? 0);
  const editable = !field.readOnly;

  const run = (action: () => void | Promise<void>) => () => {
    setMenu(null);
    field.focus();
    if (field.type === "number") field.select();
    void action();
  };
  // execCommand keeps the field's undo history and tells React about the change.
  const paste = async () => {
    const text = await navigator.clipboard.readText().catch(() => "");
    if (text) document.execCommand("insertText", false, text);
  };

  const items = [
    { key: "cut", Icon: Scissors, on: selected && editable, run: run(() => void document.execCommand("cut")) },
    { key: "copy", Icon: Copy, on: selected, run: run(() => void document.execCommand("copy")) },
    { key: "paste", Icon: ClipboardPaste, on: editable, run: run(paste) },
    { key: "selectAll", Icon: TextSelect, on: field.value !== "", run: run(() => field.select()) },
  ] as const;

  // In the body, like the dialogs: inside the launcher it would open behind them.
  return createPortal(
    <div
      ref={boxRef}
      role="menu"
      // The field keeps the focus and with it the selection.
      onPointerDown={(e) => {
        e.preventDefault();
        // An open dialog would take this for a click outside and close.
        e.stopPropagation();
      }}
      onMouseDown={(e) => e.preventDefault()}
      className="m-enter-pop pointer-events-auto fixed z-[80] min-w-[170px] rounded-xl border border-white/10 bg-[#222225] p-1.5 text-zinc-100 shadow-2xl"
    >
      {items.map(({ key, Icon, on, run }) => (
        <button
          key={key}
          type="button"
          role="menuitem"
          tabIndex={-1}
          disabled={!on}
          onClick={run}
          className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/10 hover:text-white disabled:pointer-events-none disabled:opacity-40"
        >
          <Icon className="h-3.5 w-3.5 text-zinc-400" />
          {dict.textMenu[key]}
        </button>
      ))}
    </div>,
    document.body
  );
}
