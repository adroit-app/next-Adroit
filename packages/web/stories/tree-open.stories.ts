import type { Meta, StoryObj } from "@storybook/web-components-vite";
import { content } from "../src/content.ts";
import { element } from "../src/dom.ts";
import { panes, type Resource } from "../src/layout.ts";
import { bindKeys } from "../src/page-keys.ts";
import { bindRowMenu } from "../src/row-menu-dom.ts";
import { shell } from "../src/shell.ts";
import { sidebar } from "../src/sidebar.ts";
import { NOW, SESSIONS } from "./machine.ts";

const meta: Meta = { title: "Tree open" };
export default meta;

let bound: AbortController | undefined;

/** The tree beside the content its rows open in, behind a new session's draft. */
export const FromTheTree: StoryObj = {
  beforeEach: () => () => bound?.abort(),
  render: () => {
    bound = new AbortController();
    const frame = shell();
    const session = (id: string): Resource => ({ kind: "session", machine: "fixture", id });
    const shown = element("output", { className: "layout-shown" });
    const fixture = content(frame, {
      key: "fixture.tree",
      label: (resource) => (resource.kind === "file" ? resource.path : resource.id),
      selected() {},
      changed(layout) {
        shown.textContent = layout.tabs
          .map(
            (tab) =>
              (tab.id === layout.active ? "*" : "") +
              panes(tab.root)
                .map((pane) => (pane.resource.kind === "file" ? "" : pane.resource.id))
                .join("+"),
          )
          .join(" ");
      },
      async mount(resource, pane) {
        const input = element("textarea", { ariaLabel: "Fixture input" });
        pane.center.append(input);
        return {
          close: () => input.remove(),
          unsent: () => resource.kind === "draft" && input.value !== "",
        };
      },
    });
    const tree = sidebar(() => NOW, "fixture", undefined, undefined, undefined, {
      at: (hash) => hash,
      open: (hash, where) => fixture.open(session(hash.slice("#/session/".length)), where, false),
    });
    frame.sidebar.append(tree.element);
    tree.update(SESSIONS, undefined);
    const run = bindKeys(frame, { waiting() {}, draft() {}, signal: bound.signal });
    bindRowMenu(frame.sidebar, { run }, bound.signal);
    fixture.open({ kind: "draft", machine: "fixture", id: "draft" });
    frame.element.append(shown);
    return frame.element;
  },
};
