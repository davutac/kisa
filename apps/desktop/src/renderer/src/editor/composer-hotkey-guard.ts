import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Extension } from "@tiptap/react";
import type { Editor } from "@tiptap/react";

import { isEditorShortcut } from "@/hotkeys";
import type { ComposerSendCommand } from "@/hotkeys";

// Tiptap's focus command waits for an animation frame. A key typed before
// that frame would land in the previous field, possibly a recipient.
export const focusEditor = (editor: Editor | null) => {
  if (editor === null || editor.isDestroyed || !editor.isEditable) {
    return;
  }

  editor.view.focus();
  editor.commands.scrollIntoView();
};

// ProseMirror accepts only strings as DOM attributes. Omit an unbound
// shortcut entirely, as React does for an undefined ARIA attribute.
export const editorShortcutAttributes = (
  aria?: string
): Record<string, string> =>
  aria === undefined ? {} : { "aria-keyshortcuts": aria };

const LINE_BREAK_INPUTS = new Set(["insertLineBreak", "insertParagraph"]);

// ui-sdk skips keys ProseMirror prevented. Leave shortcuts unprevented,
// except when a trigger menu handles Escape before the document does.
export const createComposerHotkeyGuard = (command?: ComposerSendCommand) =>
  Extension.create({
    addProseMirrorPlugins() {
      let isCommandEnter = false;

      return [
        new Plugin({
          key: new PluginKey("composerHotkeyGuard"),
          props: {
            handleDOMEvents: {
              beforeinput: (_view, event) => {
                if (!(
                  isCommandEnter && LINE_BREAK_INPUTS.has(event.inputType)
                )) {
                  return false;
                }

                event.preventDefault();

                return true;
              },
              keydown: (view, event) => {
                const handled = isEditorShortcut(event, command);
                isCommandEnter = handled && event.key === "Enter";

                if (
                  handled &&
                  event.key === "Escape" &&
                  view.someProp("handleKeyDown", (handle) =>
                    handle(view, event)
                  )
                ) {
                  event.preventDefault();
                }

                return handled;
              },
            },
          },
        }),
      ];
    },
    name: "composerHotkeyGuard",
    priority: 1000,
  });
