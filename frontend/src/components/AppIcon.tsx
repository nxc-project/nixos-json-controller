import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Package } from "lucide-react";
import { findExternalAppIcon } from "./external-app-icon";
import {
  collectIconCandidates,
  getActiveIconCandidate,
  isVisuallyBlankLocalImage,
  nextCandidateIndex,
} from "./app-icon-logic";

import {
  DEBUG_FALLBACK_ONLY,
  reportRenderedIcon,
  reportLoadedIcon,
  reportFailedIcon,
  reportFallback,
} from "./app-icon-diagnostics";

type AppIconProps = {
  name: string;
  packageId?: string;
  icon?: string;
  lookupLocal?: boolean;
  iconCandidates?: string[];
  imageClassName: string;
  fallbackClassName: string;
};

/** Renders a local icon first and resolves a branded external icon only as a fallback. */
function AppIcon({
  name,
  packageId = name,
  lookupLocal = false,
  icon,
  iconCandidates,
  imageClassName,
  fallbackClassName,
}: AppIconProps) {
  const [refreshedCandidates, setRefreshedCandidates] = useState<{
    packageId: string;
    name: string;
    sourceIconCandidatesKey: string;
    candidates: string[];
  } | null>(null);
  const sourceIconCandidatesKey = JSON.stringify(iconCandidates ?? []);
  // A refresh only supersedes the props used to request it. New catalog props must win.
  // Compare candidate contents rather than array identity: parents may recreate an equivalent array.
  // This opt-in mode isolates Lucide/WebView rendering from package and external image sources.
  const currentIconCandidates =
    refreshedCandidates?.packageId === packageId &&
    refreshedCandidates.name === name &&
    refreshedCandidates.sourceIconCandidatesKey === sourceIconCandidatesKey
      ? refreshedCandidates.candidates
      : iconCandidates;
  const candidates = DEBUG_FALLBACK_ONLY
    ? []
    : collectIconCandidates(icon, currentIconCandidates);
  const candidateKey = JSON.stringify(candidates);
  const [failedCandidate, setFailedCandidate] = useState<{
    key: string;
    index: number;
  } | null>(null);
  const [externalResult, setExternalResult] = useState<{
    key: string;
    src: string | null;
    done: boolean;
  } | null>(null);
  const containerRef = useRef<HTMLSpanElement>(null);
  const packageIconRef = useRef<SVGSVGElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);

  // A verified install can make a previously missing local icon available.
  // Ask Rust for fresh candidates so the current card/detail can render and persist it.
  useEffect(() => {
    let cancelled = false;
    const refresh = () => {
      void invoke<string[]>("get_icon_candidates", { package: packageId, name })
        .then((nextCandidates) => {
          if (!cancelled) {
            setRefreshedCandidates({
              packageId,
              name,
              sourceIconCandidatesKey,
              candidates: nextCandidates,
            });
          }
        })
        .catch(() => {
          // Icon refresh is best-effort; keep the existing fallback on failure.
        });
    };

    if (lookupLocal) refresh();
    const handlePackageInstalled = (event: Event) => {
      const detail = (event as CustomEvent<{ packageId?: string }>).detail;
      if (detail?.packageId === packageId) refresh();
    };
    window.addEventListener("nxc:package-installed", handlePackageInstalled);
    return () => {
      cancelled = true;
      window.removeEventListener(
        "nxc:package-installed",
        handlePackageInstalled,
      );
    };
  }, [packageId, name, sourceIconCandidatesKey, lookupLocal]);

  // Reset the effective index when the package/candidate list changes.
  const candidateIndex =
    failedCandidate?.key === candidateKey ? failedCandidate.index : 0;
  const activeIcon = getActiveIconCandidate(candidates, candidateIndex);
  const lookupKey = packageId + "|" + name;
  const externalSrc =
    !DEBUG_FALLBACK_ONLY && externalResult?.key === lookupKey
      ? externalResult.src
      : null;
  const externalComplete =
    !DEBUG_FALLBACK_ONLY &&
    externalResult?.key === lookupKey &&
    externalResult.done;
  const displayedIcon = activeIcon ?? externalSrc;

  useEffect(() => {
    if (DEBUG_FALLBACK_ONLY || activeIcon || externalComplete) return;
    const container = containerRef.current;
    if (!container) return;

    let cancelled = false;
    let started = false;
    const startLookup = () => {
      if (started) return;
      started = true;
      void findExternalAppIcon(packageId, name).then((src) => {
        if (!cancelled) setExternalResult({ key: lookupKey, src, done: true });
      });
    };

    // Do not spend requests on the whole catalog at once; only resolve icons near the viewport.
    if (typeof IntersectionObserver === "undefined") {
      startLookup();
    } else {
      const observer = new IntersectionObserver(
        (entries) => {
          if (entries.some((entry) => entry.isIntersecting)) {
            observer.disconnect();
            startLookup();
          }
        },
        { rootMargin: "120px" },
      );
      observer.observe(container);
      return () => {
        cancelled = true;
        observer.disconnect();
      };
    }

    return () => {
      cancelled = true;
    };
  }, [activeIcon, externalComplete, lookupKey, name, packageId]);

  useEffect(() => {
    reportRenderedIcon(
      name,
      containerRef.current,
      packageIconRef.current,
      imageRef.current,
    );
  }, [candidateIndex, candidateKey, displayedIcon, name]);

  useEffect(() => {
    if (!activeIcon && !externalSrc) {
      reportFallback(name);
    }
  }, [activeIcon, externalSrc, name]);

  const tryNextCandidate = () => {
    setFailedCandidate((current) => ({
      key: candidateKey,
      index: nextCandidateIndex(
        current?.key === candidateKey ? current.index : 0,
        candidates.length,
      ),
    }));
  };

  return (
    <span
      ref={containerRef}
      className="relative inline-grid place-items-center"
    >
      {!displayedIcon ? (
        <Package
          ref={packageIconRef}
          aria-hidden="true"
          className={fallbackClassName}
        />
      ) : (
        <img
          ref={imageRef}
          src={displayedIcon}
          alt=""
          aria-label={name + " icon"}
          className={imageClassName}
          loading="lazy"
          onLoad={(event) => {
            const blank = isVisuallyBlankLocalImage(event.currentTarget);
            reportLoadedIcon(
              name,
              activeIcon ? candidateIndex + 1 : "external",
              displayedIcon,
              event.currentTarget,
              blank,
            );
            if (blank) {
              if (activeIcon) tryNextCandidate();
              else setExternalResult({ key: lookupKey, src: null, done: true });
            }
          }}
          onError={() => {
            reportFailedIcon(
              name,
              activeIcon ? candidateIndex + 1 : "external",
              displayedIcon,
            );
            if (activeIcon) tryNextCandidate();
            else setExternalResult({ key: lookupKey, src: null, done: true });
          }}
        />
      )}
    </span>
  );
}

export default AppIcon;
