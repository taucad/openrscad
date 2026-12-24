import { test, expect } from "@playwright/test";
import { gotoApp, setEditor, waitForRerender } from "./helpers";

async function triangles(
  page: import("@playwright/test").Page,
): Promise<number> {
  const txt = await page.locator(".statusbar").innerText();
  const m = txt.match(/([\d,]+)\s+triangles/);
  return m ? Number(m[1].replace(/,/g, "")) : 0;
}

// $fa/$fs custom-quality tolerances now have a UI. A finer $fa must tessellate a
// curve into more triangles. Use a sphere with no script-set $fn so the injected
// tolerance actually governs.
test("custom $fa tightens tessellation (more triangles)", async ({ page }) => {
  // Render-heavy and serial: app boot, char-by-char typing, then three
  // waitForRerender/poll steps (each capped at 30s). That can overrun the
  // default 30s *test* timeout on a slow CI runner even though every render
  // itself lands in milliseconds — triple the budget so the deadline, not the
  // work, isn't the bottleneck.
  test.slow();
  await gotoApp(page);
  // Half-typed code fails to render and leaves the default model's count on show,
  // and an empty editor has none, so wait for a count that is neither.
  const first = await triangles(page);
  await waitForRerender(page, () => setEditor(page, "sphere(20);\n"));
  await expect
    .poll(async () => ![0, first].includes(await triangles(page)), {
      timeout: 30_000,
    })
    .toBe(true);
  const before = await triangles(page);

  await page.getByRole("button", { name: "Display" }).click();
  await waitForRerender(page, () =>
    page.getByRole("combobox", { name: "Quality" }).selectOption("custom"),
  );
  const fa = page.getByRole("spinbutton", { name: /\$fa/ });
  await waitForRerender(page, () => fa.fill("2")); // finer than the 12° default
  await expect
    .poll(() => triangles(page), { timeout: 30_000 })
    .toBeGreaterThan(before);
});
