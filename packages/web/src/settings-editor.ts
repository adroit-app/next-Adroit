// Adroit's own editor's settings: the languages it completes and checks.

import type { DeviceStorage } from "./device.ts";
import { element } from "./dom.ts";
import { EDITOR_LANGUAGES, keepLanguages, keptLanguages, LANGUAGES } from "./editor-languages.ts";
import { action, settingGroup, settingRow } from "./settings-form.ts";

export function editorPage(storage: DeviceStorage): HTMLElement {
  const body = element("div", { className: "settings-general" });
  const draw = () => {
    const added = keptLanguages(storage);
    const left = EDITOR_LANGUAGES.filter((one) => !added.includes(one));
    const add = element(
      "select",
      { className: "settings-select", ariaLabel: "Add a language" },
      element("option", { value: "" }, "Add a language…"),
      ...left.map((one) => element("option", { value: one }, LANGUAGES[one])),
    );
    add.addEventListener("change", () => {
      const chosen = left.find((one) => one === add.value);
      if (chosen === undefined) return;
      keepLanguages(storage, [...added, chosen]);
      draw();
    });
    body.replaceChildren(
      settingGroup(
        "Languages",
        ...(added.length === 0
          ? [
              settingRow({
                label: "None added",
                hint: "Every file is still coloured by its language.",
              }),
            ]
          : added.map((one) =>
              settingRow(
                { label: LANGUAGES[one] },
                action("x", "Remove", () => {
                  keepLanguages(
                    storage,
                    added.filter((other) => other !== one),
                  );
                  draw();
                }),
              ),
            )),
        ...(left.length === 0
          ? []
          : [
              settingRow(
                {
                  label: "Complete and check",
                  hint: "As you type in Adroit's own editor. It knows the open file alone, so it does not tell what is wrong with imports. Files opened from now on take the change.",
                },
                add,
              ),
            ]),
      ),
    );
  };
  draw();
  return body;
}
