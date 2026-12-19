import { describe, expect, it } from "vitest";
import { i18n, resolveLocale } from "@/locales";

describe("locales", () => {
  it("resolves shorthand and exact locale codes", () => {
    expect(resolveLocale("en")).toBe("en-US");
    expect(resolveLocale("ru")).toBe("ru-RU");
    expect(resolveLocale("en-US")).toBe("en-US");
    expect(resolveLocale("ru-RU")).toBe("ru-RU");
  });

  it("loads flattened app update keys for both en-US and ru-RU without namespace duplication", () => {
    const messages = i18n.global.messages.value as Record<string, Record<string, unknown>>;
    expect(messages["en-US"].app_update_title).toBe("Application Updates");
    expect(messages["ru-RU"].app_update_title).toBe("Обновление приложения");
    // Ensure old namespace object duplication is gone (key stays a plain label string, not an object)
    expect(typeof messages["en-US"].settings).toBe("string");
    expect(typeof messages["ru-RU"].settings).toBe("string");
  });
});
