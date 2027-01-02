import { vi } from "vitest";

// The unit tests draw dialogs to text, without a page. React draws no portal to text, so its content stands where it is.
vi.mock("react-dom", async (original) => ({ ...(await original<typeof import("react-dom")>()), createPortal: (children: unknown) => children }));
