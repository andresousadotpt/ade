import type { AgentOption } from "@ade/client";
import { expect, test } from "vitest";
import { FEW, fits, readFavourites, shownModels, turned, type Model } from "../src/favourite-models.ts";

const option = { id: "model", name: "Model", category: "model", value: "m11", choices: [] } as AgentOption;
const models: Model[] = Array.from({ length: 12 }, (_, i) => ({ agent: "a", option, choice: { value: `m${i}`, name: `Model ${i}`, description: i === 3 ? "Fast" : "", group: i > 5 ? "Other" : null } }));
const names = (all: Model[]) => all.map(({ choice }) => choice.value);

test("favourites that can't be read are left out", () => {
  const good = { agent: "a", option: "model", value: "m1" };
  expect(readFavourites(null)).toEqual([]);
  expect(readFavourites("{")).toEqual([]);
  expect(readFavourites('{"agent":"a"}')).toEqual([]);
  expect(readFavourites(JSON.stringify([good, null, 3, { ...good, value: 4 }, { ...good, agent: "" }]))).toEqual([good]);
});

test("a star goes on and off", () => {
  const one = { agent: "a", option: "model", value: "m1" };
  const other = { ...one, agent: "b" };
  expect(turned([one], other)).toEqual([one, other]);
  expect(turned([one, other], { ...one })).toEqual([other]);
});

test("a long list shows the first ones and the chosen one", () => {
  const chosen = ({ choice }: Model) => choice.value === "m11";
  expect(names(shownModels(models, chosen, false))).toEqual([...names(models.slice(0, FEW)), "m11"]);
  expect(shownModels(models, chosen, true)).toHaveLength(12);
  // "Show 1 more" would take the same room.
  expect(shownModels(models.slice(0, FEW + 1), () => false, false)).toHaveLength(FEW + 1);
});

test("the search looks at the name, the group and the description", () => {
  expect(names(models.filter((model) => fits(model, "fast")))).toEqual(["m3"]);
  expect(models.filter((model) => fits(model, "other model"))).toHaveLength(6);
});
