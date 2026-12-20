import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw, Trash2 } from "lucide-react";
import Sidebar from "@/components/Sidebar";
import AppIcon from "@/components/AppIcon";
import { Button } from "@/components/ui/button";
import { useAppState } from "@/lib/app-state";
import { clearSearchCache } from "@/catalog";

type Removal = {
  id: string;
  root: string;
  configuration: string;
  file: string;
  revision: string;
  output: string;
};
type App = {
  id: string;
  name: string;
  active: boolean | null;
  configured: boolean | null;
  files: string[];
  binaries: string[];
  blocked: string | null;
  removal: Removal | null;
};
type Inventory = {
  discovery: string;
  root: string | null;
  configuration: string | null;
  apps: App[];
  error: string | null;
};

function Paths({ label, paths }: { label: string; paths: string[] }) {
  return (
    <div className="mt-2">
      <dt className="text-muted-foreground">{label}</dt>
      {paths.length ? (
        paths.map((path) => (
          <dd key={path} className="break-all font-mono">
            {path}
          </dd>
        ))
      ) : (
        <dd>取得できません</dd>
      )}
    </div>
  );
}

function Confirmation({
  target,
  name,
  cancel,
  submit,
  busy,
}: {
  target: Removal;
  name: string;
  cancel: () => void;
  submit: (password: string | null) => void;
  busy: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [cached, setCached] = useState<boolean | null>(null);
  useEffect(() => {
    const current = dialog.current!;
    current.showModal();
    let alive = true;
    void invoke<boolean>("sudo_available")
      .catch(() => false)
      .then((value) => {
        if (alive) setCached(value);
      });
    return () => {
      alive = false;
      current.close();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-labelledby="confirm-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) cancel();
      }}
      className="m-auto w-[min(92vw,32rem)] rounded-2xl border bg-background p-6 text-foreground shadow-xl backdrop:bg-black/45"
    >
      <h2 id="confirm-title" className="break-words text-xl font-semibold">
        {name} を削除しますか？
      </h2>
      <p className="mt-2 text-sm text-muted-foreground">
        次の設定から宣言を削除し、システムを再構築します。
      </p>
      <dl className="my-4 rounded-xl bg-muted px-4 pt-2 pb-4 text-sm">
        <Paths label="パッケージ" paths={[target.id]} />
        <Paths label="Flake" paths={[target.root]} />
        <Paths label="Configuration" paths={[target.configuration]} />
        <Paths label="変更する設定ファイル" paths={[target.file]} />
      </dl>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (busy || cached === null) return;
          const form = event.currentTarget;
          const password = cached
            ? null
            : String(new FormData(form).get("password"));
          form.reset();
          submit(password);
        }}
      >
        {cached === false && !busy && (
          <label className="text-sm">
            sudo パスワード
            <input
              required
              name="password"
              type="password"
              autoComplete="current-password"
              className="mt-2 block w-full rounded-lg border p-2"
            />
          </label>
        )}
        <div className="mt-6 flex justify-end gap-3">
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={cancel}
          >
            キャンセル
          </Button>
          <Button
            type="submit"
            variant="destructive"
            disabled={busy || cached === null}
          >
            {busy ? "削除・再構築中…" : "削除を確定"}
          </Button>
        </div>
      </form>
    </dialog>
  );
}

export default function Installed() {
  const [data, setData] = useState<Inventory | null>(null);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState<App | null>(null);
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  const request = useRef(0);
  const { markPackageNeedsVerification, refreshPackage, installPhases } =
    useAppState();
  const load = useCallback(async () => {
    const revision = ++request.current;
    setData(null);
    setError("");
    try {
      const result = await invoke<Inventory>("list_installed");
      if (request.current === revision) setData(result);
    } catch (err) {
      if (request.current === revision)
        setError("一覧の取得に失敗しました。" + String(err));
    }
  }, []);
  useLayoutEffect(() => {
    window.scrollTo(0, 0);
  }, []);
  useEffect(() => {
    const timer = setTimeout(() => void load(), 0);
    return () => {
      clearTimeout(timer);
    };
  }, [load]);

  async function remove(password: string | null) {
    const confirmed = pending?.removal;
    if (!confirmed || lock.current) return;
    lock.current = true;
    setBusy(true);
    setMessage("");
    try {
      await invoke("remove_app", { confirmed, password });
      setMessage(confirmed.id + " を削除しました。");
    } catch (err) {
      setMessage("削除に失敗しました。" + String(err));
    } finally {
      setPending(null);
      markPackageNeedsVerification(confirmed.id);
      clearSearchCache();
      await invoke("refresh_local_icon_cache").catch(() => {});
      await Promise.all([
        load(),
        refreshPackage(confirmed.id).catch(() =>
          setMessage(
            (previous) =>
              previous + " 検索画面の状態を再取得できませんでした。",
          ),
        ),
      ]);
      setBusy(false);
      lock.current = false;
    }
  }
  return (
    <div className="flex min-h-[calc(100vh-2.5rem)] flex-col lg:flex-row">
      <Sidebar />
      <main className="mx-auto w-full min-w-0 max-w-6xl p-5 sm:p-8">
        <header className="flex items-center justify-between gap-2">
          <h1 className="text-3xl font-semibold tracking-tight">
            インストール済み
          </h1>
          <Button
            variant="outline"
            disabled={busy || (!data && !error)}
            onClick={() => {
              setMessage("");
              void load();
            }}
          >
            <RefreshCw />
            再読み込み
          </Button>
        </header>
        <p className="mt-3 text-sm text-muted-foreground">
          現在の Discovery
          が参照する設定のアプリを表示します。ほかの方法で導入したアプリは管理対象外です。
        </p>
        {message && (
          <p role="status" className="mt-4 break-words rounded-lg bg-muted p-4">
            {message}
          </p>
        )}
        {data && (
          <dl className="my-6 grid gap-x-6 rounded-xl border bg-card px-5 pt-2 pb-4 text-sm sm:grid-cols-2">
            <Paths label="Flake ルート" paths={data.root ? [data.root] : []} />
            <Paths
              label="Configuration"
              paths={data.configuration ? [data.configuration] : []}
            />
            <div className="col-span-full">
              <Paths label="Discovery 保存先" paths={[data.discovery]} />
            </div>
          </dl>
        )}
        {!data && !error && (
          <p role="status" className="mt-6">
            設定とシステムの状態を取得中…
          </p>
        )}
        {(error || data?.error) && (
          <p role="alert" className="mt-4 text-destructive">
            {error || data?.error}
          </p>
        )}
        {data &&
          !data.error &&
          (data.apps.length === 0 ? (
            <p>この設定に登録されたアプリはありません。</p>
          ) : (
            <>
              <h2 className="mb-3 font-semibold">
                設定内のアプリ · {data.apps.length} 件
              </h2>
              <ul className="divide-y rounded-xl border bg-card">
                {data.apps.map((app) => (
                  <li key={app.id} className="p-5">
                    <div className="flex items-center gap-4">
                      <div className="grid size-12 shrink-0 place-items-center rounded-xl bg-muted">
                        <AppIcon
                          lookupLocal
                          name={app.name}
                          packageId={app.id}
                          imageClassName="size-10 object-contain"
                          fallbackClassName="size-7 text-muted-foreground"
                        />
                      </div>
                      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-3">
                        <div className="min-w-0 flex-1 basis-40 break-all">
                          <h3 className="font-semibold">{app.name}</h3>
                          <code className="text-xs text-muted-foreground">
                            {app.id}
                          </code>
                        </div>
                        <div className="flex flex-wrap gap-2 text-xs font-medium">
                          <span className="rounded-md bg-muted px-2 py-1">
                            {app.configured === null
                              ? "設定：不明"
                              : app.configured
                                ? "設定：登録済み"
                                : "設定：管理対象外"}
                          </span>
                          <span
                            className={
                              app.active
                                ? "rounded-md bg-primary/10 px-2 py-1 text-primary"
                                : "rounded-md bg-muted px-2 py-1"
                            }
                          >
                            {app.active === null
                              ? "システム：不明"
                              : app.active
                                ? "システム：反映済み"
                                : "システム：未反映"}
                          </span>
                        </div>
                      </div>
                      <div className="w-20 text-right">
                        {app.removal &&
                          !app.blocked &&
                          app.configured === true &&
                          app.active !== null && (
                            <Button
                              variant="destructive"
                              disabled={
                                busy || Object.keys(installPhases).length > 0
                              }
                              onClick={() => setPending(app)}
                            >
                              <Trash2 />
                              削除
                            </Button>
                          )}
                      </div>
                    </div>
                    {app.blocked && (
                      <p className="mt-2 text-sm text-muted-foreground sm:ml-16">
                        {app.blocked}
                      </p>
                    )}
                    <details className="mt-2 text-sm sm:ml-16">
                      <summary className="cursor-pointer text-primary">
                        詳細
                      </summary>
                      <dl>
                        <Paths label="宣言元" paths={app.files} />
                        <Paths label="実行ファイル" paths={app.binaries} />
                      </dl>
                    </details>
                  </li>
                ))}
              </ul>
            </>
          ))}
        {pending?.removal && (
          <Confirmation
            target={pending.removal}
            name={pending.name}
            busy={busy}
            cancel={() => {
              setPending(null);
              setMessage("削除をキャンセルしました。");
            }}
            submit={remove}
          />
        )}
      </main>
    </div>
  );
}
