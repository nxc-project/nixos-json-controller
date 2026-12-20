import { invoke } from "@tauri-apps/api/core";

/** Check flags before reading layout or creating diagnostic payloads. */
function accepts(subjectName: string) {
  if (import.meta.env.VITE_ICON_DEBUG !== "1") return false;

  const packageFilter =
    import.meta.env.VITE_ICON_DEBUG_PACKAGE?.trim().toLowerCase();
  if (packageFilter) {
    const separator = subjectName.indexOf(":");
    const subject =
      separator === -1 ? subjectName : subjectName.slice(0, separator);
    if (!subject.toLowerCase().includes(packageFilter)) return false;
  }

  return true;
}

function send(message: string) {
  void invoke("log_icon_debug", { message }).catch(() => {
    // The component can also be rendered outside Tauri during frontend development.
  });
}

/** Describes an icon source without logging its full URL or data payload. */
function describeIconSource(source: string): string {
  if (source.startsWith("data:image/png;base64,"))
    return "PNG (" + source.length + " chars)";
  if (
    source.startsWith("data:image/svg+xml;base64,") ||
    source.startsWith("data:image/svg+xml;charset=utf-8,")
  ) {
    return "SVG (" + source.length + " chars)";
  }
  if (source.startsWith("data:image/jpeg;base64,"))
    return "JPEG (" + source.length + " chars)";
  if (source.startsWith("data:"))
    return "data URL (" + source.length + " chars)";
  return source.startsWith("https://") || source.startsWith("http://")
    ? "remote URL"
    : "unknown source";
}

export const DEBUG_FALLBACK_ONLY =
  import.meta.env.VITE_ICON_DEBUG_FALLBACK_ONLY === "1";

/** Captures computed CSS and layout metrics for a rendered element. */
function describeRenderedElement(element: Element) {
  const rect = element.getBoundingClientRect();
  const style = window.getComputedStyle(element);
  const htmlElement = element as HTMLElement;

  return {
    tag: element.tagName.toLowerCase(),
    className: element.getAttribute("class"),
    bounds: {
      x: Number(rect.x.toFixed(2)),
      y: Number(rect.y.toFixed(2)),
      left: Number(rect.left.toFixed(2)),
      top: Number(rect.top.toFixed(2)),
      right: Number(rect.right.toFixed(2)),
      bottom: Number(rect.bottom.toFixed(2)),
      width: Number(rect.width.toFixed(2)),
      height: Number(rect.height.toFixed(2)),
    },
    cssSize: {
      width: style.width,
      height: style.height,
      minWidth: style.minWidth,
      maxWidth: style.maxWidth,
      minHeight: style.minHeight,
      maxHeight: style.maxHeight,
      boxSizing: style.boxSizing,
      fontSize: style.fontSize,
      zoom: style.zoom,
      transform: style.transform,
      translate: style.translate,
      scale: style.scale,
      rotate: style.rotate,
    },
    layoutSize: {
      offsetWidth: Number.isFinite(htmlElement.offsetWidth)
        ? htmlElement.offsetWidth
        : null,
      offsetHeight: Number.isFinite(htmlElement.offsetHeight)
        ? htmlElement.offsetHeight
        : null,
      clientWidth: Number.isFinite(htmlElement.clientWidth)
        ? htmlElement.clientWidth
        : null,
      clientHeight: Number.isFinite(htmlElement.clientHeight)
        ? htmlElement.clientHeight
        : null,
    },
    display: style.display,
    visibility: style.visibility,
    opacity: style.opacity,
    color: style.color,
    stroke: style.stroke,
    fill: style.fill,
    backgroundColor: style.backgroundColor,
    overflow: style.overflow,
    position: style.position,
    zIndex: style.zIndex,
  };
}

/** Collects rendering diagnostics from an element up to the document root. */
function describeAncestors(element: Element) {
  const ancestors: ReturnType<typeof describeRenderedElement>[] = [];
  let current: Element | null = element;

  while (current) {
    ancestors.push(describeRenderedElement(current));
    if (current === document.documentElement) break;
    current = current.parentElement;
  }

  return ancestors;
}

export function reportRenderedIcon(
  name: string,
  container: Element | null,
  svg: SVGSVGElement | null,
  image: HTMLImageElement | null,
) {
  if (!accepts(name)) return;
  const renderedElement = image ?? svg;
  if (!container || !renderedElement) return;

  const ancestors = describeAncestors(renderedElement);
  const pathStyles = svg
    ? Array.from(svg.querySelectorAll("path"))
        .slice(0, 3)
        .map((path) => {
          const style = window.getComputedStyle(path);
          return {
            stroke: style.stroke,
            fill: style.fill,
            opacity: style.opacity,
            pathLength: path.getAttribute("d")?.length ?? 0,
          };
        })
    : [];

  send(
    name +
      ": rendered DOM " +
      JSON.stringify({
        fallbackOnly: DEBUG_FALLBACK_ONLY,
        viewport: {
          devicePixelRatio: window.devicePixelRatio,
          innerWidth: window.innerWidth,
          innerHeight: window.innerHeight,
          outerWidth: window.outerWidth,
          outerHeight: window.outerHeight,
          screenWidth: window.screen.width,
          screenHeight: window.screen.height,
          documentWidth: document.documentElement.clientWidth,
          documentHeight: document.documentElement.clientHeight,
          visualViewport: window.visualViewport
            ? {
                width: window.visualViewport.width,
                height: window.visualViewport.height,
                scale: window.visualViewport.scale,
                offsetLeft: window.visualViewport.offsetLeft,
                offsetTop: window.visualViewport.offsetTop,
              }
            : null,
        },
        container: describeRenderedElement(container),
        packageSvg: svg
          ? {
              ...describeRenderedElement(svg),
              widthAttribute: svg.getAttribute("width"),
              heightAttribute: svg.getAttribute("height"),
              viewBox: svg.getAttribute("viewBox"),
              strokeAttribute: svg.getAttribute("stroke"),
              fillAttribute: svg.getAttribute("fill"),
              pathCount: svg.querySelectorAll("path").length,
              samplePaths: pathStyles,
            }
          : null,
        ancestors,
        image: image
          ? {
              ...describeRenderedElement(image),
              source: describeIconSource(image.currentSrc || image.src),
              naturalWidth: image.naturalWidth,
              naturalHeight: image.naturalHeight,
            }
          : null,
      }),
  );
}

export function reportFallback(name: string) {
  if (!accepts(name)) return;
  const fallbackMessage = DEBUG_FALLBACK_ONLY
    ? ": forced generic fallback; external lookup disabled"
    : ": no local icon candidate; showing generic fallback while checking external source";
  send(name + fallbackMessage);
}

export function reportLoadedIcon(
  name: string,
  candidate: number | "external",
  displayedIcon: string,
  image: HTMLImageElement,
  blank: boolean,
) {
  if (!accepts(name)) return;
  send(
    name +
      ": loaded candidate " +
      candidate +
      "; source=" +
      describeIconSource(displayedIcon) +
      "; visuallyBlank=" +
      blank +
      "; image=" +
      JSON.stringify({
        ...describeRenderedElement(image),
        source: describeIconSource(image.currentSrc || image.src),
        naturalWidth: image.naturalWidth,
        naturalHeight: image.naturalHeight,
      }),
  );
}

export function reportFailedIcon(
  name: string,
  candidate: number | "external",
  displayedIcon: string,
) {
  if (!accepts(name)) return;
  send(
    name +
      ": failed candidate " +
      candidate +
      "; source=" +
      describeIconSource(displayedIcon),
  );
}
