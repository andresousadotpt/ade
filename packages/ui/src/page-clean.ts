import { showHidden, withoutHidden } from "./hidden-characters.ts";

// Builds a page of an agent again, from parts that are known to be harmless. docs/pages.md is the contract.
// Nothing here is needed against scripts or the network: the frame and its policy stop those. This is for what a page without
// them can still do: move, blur, take the scrolling, take text, or open something of the system.

/** With each copy that `use` makes. */
const MOST = 5_000;
/** In a part that the browser draws again and again, such as the end of an arrow. */
const MOST_REPEATED = 50;

const words = (text: string) => new Set(text.split(/\s+/));
const HTML = words(`abbr address article aside b bdi bdo big blockquote br button caption center cite code col colgroup data dd del details dfn div dl dt em
  fieldset figcaption figure font footer h1 h2 h3 h4 h5 h6 header hgroup hr i img input ins kbd label legend li main mark menu meter nav ol optgroup option output
  p pre progress q rp rt ruby s samp section select small span strike strong style sub summary sup table tbody td textarea tfoot th thead time tr tt u ul var wbr`);
const SVG = words("circle clipPath defs desc ellipse foreignObject g image line linearGradient marker path pattern polygon polyline radialGradient rect stop style svg switch symbol text textPath title tspan use");
/** What is in them goes as well. Of others that are not known, only the element itself goes. */
const WHOLE = words("script template noscript noembed noframes title math iframe object canvas datalist filter animate set xmp plaintext");
/** Drawn again for each thing that names them. */
const REPEATED = words("pattern marker clipPath");

const ATTRIBUTES = words(`class id style title lang dir role alt width height colspan rowspan span scope headers open start reversed value checked placeholder name for min max low high optimum
  disabled hidden size rows cols label selected align valign datetime type multiple color face
  viewBox preserveAspectRatio d points x y x1 y1 x2 y2 cx cy r rx ry fx fy fr dx dy rotate pathLength transform offset gradientUnits gradientTransform spreadMethod
  patternUnits patternContentUnits patternTransform clipPathUnits markerUnits markerWidth markerHeight refX refY orient textLength lengthAdjust startOffset method spacing side xmlns version`);
const TEXTS = words("title alt placeholder label value");

const PROPERTIES = new RegExp(`^(${[
  "--.+", "color", "background.*", "border.*", "outline.*", "box-(shadow|sizing|decoration-break)", "opacity", "display", "visibility", "position", "inset.*", "top|right|bottom|left", "z-index", "float", "clear",
  "((min|max)-)?(width|height|inline-size|block-size)", "aspect-ratio", "margin.*", "padding.*", "overflow(-[xy]|-wrap|-inline|-block)?", "flex.*", "order", "(align|justify|place)-.+", "(row-|column-)?gap", "grid.*", "column.*", "break-.+",
  "font.*", "line-height", "letter-spacing", "word-.+", "white-space.*", "text-.+", "tab-size", "hyphens", "hyphenate-character", "direction", "unicode-bidi", "writing-mode", "vertical-align", "list-style.*", "counter-.+", "content", "quotes",
  "table-layout", "caption-side", "empty-cells", "object-(fit|position|view-box)", "transform(-origin|-box)?", "clip-(path|rule)", "fill.*", "stroke.*", "stop-.+", "marker.*", "paint-order", "accent-color", "appearance", "c?[xy]", "r[xy]?", "d",
  "(dominant|alignment)-baseline", "baseline-s.+", "(shape|image)-rendering", "vector-effect", "pointer-events", "scrollbar-(width|color|gutter)", "isolation", "container.*", "line-clamp", "-webkit-(line-clamp|box-orient|text-fill-color|text-stroke.*|font-smoothing)",
].join("|")})$`);
/** Loads something, or gives an element a picture of its own on the graphics card. An address can only name a part of the page. */
const UNSAFE = /url\((?!\s*["']?#)|image-set|cross-fade|element\(|paint\(|\bsrc\(|3d\(|translatez|(rotate|scale)z?[xyz]\(|perspective/i;
/** What sticks to the window is drawn again with each bit of scrolling. A part of a short form with a variable has no value here. */
const ONLY: Record<string, RegExp> = { position: /^(static|relative|absolute|initial|unset|inherit)$/, "background-attachment": /^(scroll|local|initial|unset)(,\s*(scroll|local|initial))*$/ };
const RULES = words("CSSStyleRule CSSMediaRule CSSSupportsRule CSSContainerRule CSSLayerBlockRule CSSLayerStatementRule CSSNestedDeclarations");

const isUnsafe = (value: string) => UNSAFE.test(value) || (value.includes("\\") && value.includes("var("));

function cleanStyle(style: CSSStyleDeclaration): void {
  for (const name of Array.from(style)) {
    const value = style.getPropertyValue(name);
    if (!PROPERTIES.test(name) || isUnsafe(value) || (name.startsWith("--") && value.includes("\\")) || (value !== "" && ONLY[name]?.test(value.trim()) === false)) style.removeProperty(name);
  }
  // A short form with a variable in it has no value for each of its parts.
  if (isUnsafe(style.cssText)) style.cssText = "";
}

/** Whether the rule can stay, without what is wrong in it. */
function cleanRule(rule: CSSRule): boolean {
  if (!RULES.has(rule.constructor.name)) return false;
  if ("style" in rule) cleanStyle(rule.style as CSSStyleDeclaration);
  if ("cssRules" in rule) {
    const { cssRules } = rule as CSSGroupingRule;
    for (let i = cssRules.length - 1; i >= 0; i--) if (!cleanRule(cssRules[i]!)) (rule as CSSGroupingRule).deleteRule(i);
  }
  return true;
}

function cleanSheet(text: string): string {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(text);
  const clean = Array.from(sheet.cssRules).filter(cleanRule).map((rule) => rule.cssText).join("\n");
  return withoutHidden(clean).text.replaceAll("</", "<\\/");
}

/** A wide space and a place to break a word are normal here. */
const shown = (text: string) => text.replace(/[^\p{Zs}\u00AD]+/gu, (part) => showHidden(part).text);

/** A picture in the page that stands still. A browser looks at what is in it, and not at what it is called. */
export function isStill(address: string): boolean {
  const data = /^data:image\/(?:png|jpeg|webp);base64,([A-Za-z0-9+/=\s]+)$/i.exec(address);
  if (!data) return false;
  let bytes: string;
  try {
    bytes = atob(data[1]!);
  } catch {
    return false;
  }
  if (bytes.startsWith("\xFF\xD8\xFF")) return true;
  if (bytes.startsWith("\x89PNG\r\n\x1A\n")) return !bytes.includes("acTL");
  return bytes.startsWith("RIFF") && bytes.slice(8, 12) === "WEBP" && !/ANIM|ANMF/.test(bytes);
}

const SVG_NAME = "http://www.w3.org/2000/svg";
const sizeOf = (element: Element) => element.getElementsByTagName("*").length + 1;
/** Not with `querySelector`, which would need the name as a selector. */
const partOf = (root: ParentNode, name: string) => Array.from(root.querySelectorAll("[id]")).find(({ id }) => id === name);

function copyAttributes(from: Element, to: Element, isRepeated: boolean): void {
  for (const { name, value } of Array.from(from.attributes)) {
    if (name === "style") {
      const { style } = from as HTMLElement;
      cleanStyle(style);
      if (style.cssText !== "") to.setAttribute("style", withoutHidden(style.cssText).text);
    } else if (TEXTS.has(name)) to.setAttribute(name, shown(value));
    else if (ATTRIBUTES.has(name) || /^(aria|data)-[a-z0-9-]+$/.test(name)) to.setAttribute(name, value);
    // In SVG, most of what CSS can say is an attribute as well.
    else if (to.namespaceURI === SVG_NAME && PROPERTIES.test(name) && !name.startsWith("--") && !isUnsafe(value) && !(isRepeated && value.includes("url("))) to.setAttribute(name, value);
  }
  const address = from.getAttribute(to.localName === "img" ? "src" : "href") ?? from.getAttributeNS("http://www.w3.org/1999/xlink", "href");
  if (address === null) return;
  if (to.localName === "img" || to.localName === "image") {
    if (isStill(address)) to.setAttribute(to.localName === "img" ? "src" : "href", address);
  } else if (/^(use|textPath|linearGradient|radialGradient|pattern)$/.test(to.localName) && address.startsWith("#") && !isRepeated) to.setAttribute("href", address);
}

function copy(from: Node, to: Element, repeated: boolean): void {
  const page = to.ownerDocument;
  for (const node of Array.from(from.childNodes)) {
    if (node.nodeType === Node.TEXT_NODE) to.append(shown(node.nodeValue ?? ""));
    if (!(node instanceof Element)) continue;
    const isSvg = node.namespaceURI === SVG_NAME;
    const name = node.localName;
    if (!(isSvg ? SVG : HTML).has(name)) {
      if (!WHOLE.has(name)) copy(node, to, repeated);
      continue;
    }
    if (name === "style") {
      const style = isSvg ? page.createElementNS(SVG_NAME, name) : page.createElement(name);
      style.textContent = cleanSheet(node.textContent);
      to.append(style);
      continue;
    }
    const isRepeated = repeated || (isSvg && REPEATED.has(name));
    if (isRepeated && (name === "use" || name === "foreignObject" || (!repeated && sizeOf(node) > MOST_REPEATED))) continue;
    const element = isSvg ? page.createElementNS(SVG_NAME, name) : page.createElement(name);
    copyAttributes(node, element, isRepeated);
    copy(node, element, isRepeated);
    if (/^(input|select|textarea)$/.test(name) && !/^(radio|checkbox)$/i.test(element.getAttribute("type") ?? "")) element.setAttribute("disabled", "");
    // Without a value, it moves all the time.
    if (name === "progress" && !(Number.parseFloat(element.getAttribute("value") ?? "") >= 0)) element.setAttribute("value", "0");
    to.append(element);
  }
}

/** One copy can't make more copies, and all of them count. */
function countAll(body: Element): number {
  let all = sizeOf(body);
  for (const use of Array.from(body.querySelectorAll("use"))) {
    const part = partOf(body, use.getAttribute("href")?.slice(1) ?? "");
    if (!part || part.contains(use) || part.localName === "use" || part.querySelector("use")) use.remove();
    else all += sizeOf(part);
    if (all > MOST) break;
  }
  return all;
}

const namesOf = (root: Element) => Array.from(root.getElementsByTagName("*"), ({ localName, namespaceURI }) => `${namespaceURI} ${localName}`).join("\n");

/** The body of the page, and how many parts the browser draws. */
export type CleanPage = { body: string; parts: number };

/** Nothing when it has too much in it. */
export function cleanPage(html: string): CleanPage | undefined {
  let text = html;
  // What is written down can be read in another way. Then it is built again from that.
  for (let i = 0; i < 3; i++) {
    const given = new DOMParser().parseFromString(text, "text/html");
    const { body } = document.implementation.createHTMLDocument("");
    copyAttributes(given.body, body, false);
    copy(given.head, body, false);
    copy(given.body, body, false);
    const parts = countAll(body);
    if (parts > MOST) return undefined;
    text = body.outerHTML;
    if (namesOf(new DOMParser().parseFromString(text, "text/html").body) === namesOf(body)) return { body: text, parts };
  }
  return undefined;
}
