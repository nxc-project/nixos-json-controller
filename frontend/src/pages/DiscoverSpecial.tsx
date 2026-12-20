import { Code2, Sprout } from "lucide-react";
import AppCard from "@/components/AppCard";
import type { App } from "@/catalog";
import { useAppState } from "@/lib/app-state";
import { collections } from "./discover-special";

function LoungeCat() {
  return (
    <div className="flex flex-wrap items-center justify-center gap-6 rounded-2xl border border-primary/15 bg-gradient-to-br from-primary/10 to-card p-9">
      <svg
        aria-hidden="true"
        viewBox="0 0 132 106"
        className="w-32 text-primary motion-safe:animate-in motion-safe:fade-in motion-safe:duration-500"
      >
        <ellipse
          cx="66"
          cy="97"
          rx="56"
          ry="5"
          fill="currentColor"
          opacity=".12"
        />
        <g
          stroke="currentColor"
          strokeWidth="3"
          strokeLinejoin="round"
          strokeLinecap="round"
          fill="none"
        >
          <path
            d="M99 89Q126 89 120 67Q116 57 111 66Q119 79 98 78"
            fill="#93c5fd"
          />
          <path
            d="M29 36L31 9L51 23Q65 19 79 23L99 9L101 36Q116 82 65 84Q14 82 29 36Z"
            fill="#eff6ff"
          />
          <path d="M41 45q5 8 10 0m28 0q5 8 10 0M60 52q5 6 10 0M34 52l-14 -3m14 8l-14 3m76 -8l14 -3m-14 8l14 3" />
          <path
            d="M22 68Q20 63 26 63H104Q110 63 108 68L101 95H29Z"
            fill="currentColor"
          />
          <path
            d="M20 96h90M65 70v18m-8 -14 16 10m-16 0 16 -10"
            stroke="white"
          />
          <path d="M9 23h10m-5 -5v10m97 5h12m-6 -6v12" />
        </g>
      </svg>
      <div>
        <h2 className="text-xl font-bold">NXC LOUNGE の看板ねこ</h2>
        <p className="mt-2 text-muted-foreground">
          きょうのビルドは、ひなたで待つにゃ。
        </p>
      </div>
    </div>
  );
}

export default function DiscoverSpecial({
  mode,
  apps,
}: {
  mode: keyof typeof collections | ":nya";
  apps: App[] | null;
}) {
  const { states, loading } = useAppState();
  if (mode === ":nya") return <LoungeCat />;
  const { title, items } = collections[mode];
  const Icon = mode === ":dev" ? Code2 : Sprout;
  const cards = items.flatMap(([id, category, description]) => {
    const app = apps?.find((a) => a.id === id);
    if (!app) return [];
    const state = states[id];
    return [
      <AppCard
        key={id}
        {...app}
        category={category}
        description={description}
        tags={[]}
        installed={state?.active === true}
        configured={state?.configured}
        statusKnown={typeof state?.active === "boolean"}
        statusLoading={loading && !state}
        searchQuery={mode}
      />,
    ];
  });
  return (
    <section className="space-y-4">
      <h2 className="flex items-center gap-3 text-xl font-bold">
        <span className="rounded-xl bg-primary/10 p-2 text-primary">
          <Icon aria-hidden="true" />
        </span>
        {title}
      </h2>
      <div className="divide-y rounded-2xl border bg-card px-5 shadow-sm">
        {cards}
        {cards.length < items.length && (
          <p role="status" className="py-4 text-sm text-muted-foreground">
            {apps
              ? "カタログで確認できないアプリは表示していません。"
              : "アプリを確認しています…"}
          </p>
        )}
      </div>
    </section>
  );
}
