import { useEffect, useRef } from "react";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap, lineNumbers } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { json } from "@codemirror/lang-json";

export interface CodeMirrorPoolProps {
  value: string;
  onChange: (nextValue: string) => void;
  /** Keep the pooled EditorView mounted and hide with CSS when false. */
  visible?: boolean;
  /** Logical editor slot key; each slot retains its own EditorState (undo stack & selection). */
  slotKey?: string;
  /** Syntax mode dynamically reconfigured via a CM6 Compartment without losing undo history. */
  language?: "json" | "plain";
  ariaLabel?: string;
}

const radomeCmTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--radome-canvas)",
    color: "var(--radome-text)",
    fontSize: "13px",
  },
  ".cm-content": {
    caretColor: "var(--radome-accent)",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--radome-accent)",
  },
  ".cm-gutters": {
    backgroundColor: "var(--radome-surface)",
    color: "var(--radome-muted)",
    borderRight: "1px solid var(--radome-border)",
  },
  ".cm-activeLineGutter": {
    backgroundColor: "var(--radome-elevated)",
    color: "var(--radome-text)",
  },
  ".cm-activeLine": {
    backgroundColor: "transparent",
  },
  "&.cm-focused .cm-selectionBackground, ::selection": {
    backgroundColor: "rgba(34, 211, 238, 0.22)",
  },
});

/**
 * Single pooled CodeMirror 6 instance reused across body/script/protocol panes.
 * Never mount per-row editors for headers or query tables, and never destroy
 * the EditorView when hiding tabs (use CSS `hidden` via `visible={false}`).
 */
export function CodeMirrorPool({
  value,
  onChange,
  visible = true,
  slotKey = "body",
  language = "json",
  ariaLabel = "Request body",
}: CodeMirrorPoolProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const statesRef = useRef<Map<string, EditorState>>(new Map());
  const compartmentsRef = useRef<Map<string, Compartment>>(new Map());
  const activeSlotRef = useRef<string>(slotKey);
  const isExternalSyncRef = useRef<boolean>(false);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  const getLanguageCompartment = (slot: string): Compartment => {
    let comp = compartmentsRef.current.get(slot);
    if (!comp) {
      comp = new Compartment();
      compartmentsRef.current.set(slot, comp);
    }
    return comp;
  };

  const createSlotState = (
    slot: string,
    doc: string,
    lang: "json" | "plain",
    label: string,
  ): EditorState => {
    const langComp = getLanguageCompartment(slot);
    const extensions: Extension[] = [
      radomeCmTheme,
      lineNumbers(),
      history(),
      keymap.of([...defaultKeymap, ...historyKeymap]),
      langComp.of(lang === "json" ? json() : []),
      EditorView.contentAttributes.of({ "aria-label": label }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged && !isExternalSyncRef.current) {
          onChangeRef.current(update.state.doc.toString());
        }
      }),
    ];
    return EditorState.create({ doc, extensions });
  };

  useEffect(() => {
    const host = hostRef.current;
    if (!host) {
      return;
    }

    const initialState = createSlotState(slotKey, value, language, ariaLabel);
    statesRef.current.set(slotKey, initialState);
    activeSlotRef.current = slotKey;

    const view = new EditorView({ state: initialState, parent: host });
    viewRef.current = view;

    return () => {
      view.destroy();
      viewRef.current = null;
      statesRef.current.clear();
      compartmentsRef.current.clear();
    };
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    if (activeSlotRef.current !== slotKey) {
      statesRef.current.set(activeSlotRef.current, view.state);
      let nextState = statesRef.current.get(slotKey);
      if (!nextState) {
        nextState = createSlotState(slotKey, value, language, ariaLabel);
        statesRef.current.set(slotKey, nextState);
      }
      view.setState(nextState);
      activeSlotRef.current = slotKey;
    }
  }, [slotKey, ariaLabel]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    const langComp = getLanguageCompartment(activeSlotRef.current);
    view.dispatch({
      effects: langComp.reconfigure(language === "json" ? json() : []),
    });
  }, [language, slotKey]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) {
      return;
    }
    const current = view.state.doc.toString();
    if (current !== value) {
      isExternalSyncRef.current = true;
      try {
        view.dispatch({
          changes: { from: 0, to: current.length, insert: value },
        });
      } finally {
        isExternalSyncRef.current = false;
      }
    }
  }, [value, slotKey]);

  return (
    <div
      ref={hostRef}
      data-cm-slot={slotKey}
      data-cm-lang={language}
      aria-hidden={!visible}
      className={`h-full w-full overflow-hidden rounded border border-[#24324E] ${
        visible ? "block" : "hidden"
      }`}
    />
  );
}
