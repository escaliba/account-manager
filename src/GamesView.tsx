import { useEffect, useRef, useState } from "react";
import { type Game, type Games, searchGames } from "./api";
import { Icon } from "./Icon";

const SEARCH_DELAY = 350;
const players = new Intl.NumberFormat("en");

interface Props {
  games: Games;
  onPick: (game: Game) => void;
  onStar: (game: Game, add: boolean) => void;
  onRename: (game: Game, label: string) => void;
  onUndo: () => void;
  onClose: () => void;
}

export function GamesView({ games, onPick, onStar, onRename, onUndo, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<Game[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const latest = useRef("");

  useEffect(() => {
    const wanted = query.trim();
    latest.current = wanted;
    setProblem(null);
    if (wanted.length < 2) {
      setFound(null);
      return;
    }
    const timer = setTimeout(async () => {
      try {
        const results = await searchGames(wanted);
        if (latest.current === wanted) setFound(results);
      } catch (error) {
        if (latest.current === wanted) setProblem(String(error));
      }
    }, SEARCH_DELAY);
    return () => clearTimeout(timer);
  }, [query]);

  useEffect(() => {
    const undo = (event: KeyboardEvent) => {
      const typing = (document.activeElement as HTMLInputElement | null)?.value;
      if (!event.ctrlKey || event.shiftKey || event.key.toLowerCase() !== "z" || typing) return;
      event.preventDefault();
      onUndo();
    };
    addEventListener("keydown", undo);
    return () => removeEventListener("keydown", undo);
  }, [onUndo]);

  const row = (game: Game, editable: boolean) => {
    const starred = games.favorites.some((favorite) => favorite.text === game.text);
    return (
      <li key={game.text}>
        {editable && renaming === game.text ? (
          <input
            className="rename"
            autoFocus
            defaultValue={game.name}
            aria-label="Name"
            spellCheck={false}
            onFocus={(event) => event.target.select()}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                event.currentTarget.value = game.name;
              }
              if (event.key === "Escape" || event.key === "Enter") event.currentTarget.blur();
            }}
            onBlur={(event) => {
              setRenaming(null);
              if (event.target.value.trim() !== game.name) onRename(game, event.target.value);
            }}
          />
        ) : (
          <button type="button" className="game" onClick={() => onPick(game)}>
            <span className="face">{game.icon && <img src={game.icon} alt="" />}</span>
            <span className="who">
              {game.name}
              {game.private && <i>Private server</i>}
            </span>
            {game.players !== null && <b>{players.format(game.players)}</b>}
          </button>
        )}
        {editable && (
          <button
            type="button"
            className="bare"
            aria-label={`Rename ${game.name}`}
            title="Rename"
            onClick={() => setRenaming(game.text)}
          >
            <Icon name="pencil" />
          </button>
        )}
        <button
          type="button"
          className="bare star"
          aria-label={`Favorite ${game.name}`}
          aria-pressed={starred}
          title={starred ? "Unfavorite" : "Favorite"}
          onClick={() => onStar(game, !starred)}
        >
          <Icon name="star" />
        </button>
      </li>
    );
  };

  const part = (title: string, list: Game[], editable: boolean) =>
    list.length > 0 && (
      <li className="group">
        <h3>{title}</h3>
        <ul>{list.map((game) => row(game, editable))}</ul>
      </li>
    );

  const nothing =
    problem ??
    (found
      ? found.length === 0 && "Nothing found"
      : games.favorites.length + games.recent.length === 0 && "No games yet");

  return (
    <div
      className="pane"
      onKeyDown={(event) => event.key === "Escape" && !event.defaultPrevented && onClose()}
    >
      <div className="tools">
        <input
          autoFocus
          value={query}
          placeholder="Search Roblox games"
          aria-label="Search Roblox games"
          spellCheck={false}
          onChange={(event) => setQuery(event.target.value)}
        />
        <button type="button" onClick={onClose}>
          Back
        </button>
      </div>
      <ul className="games">
        {!problem && found?.map((game) => row(game, false))}
        {!problem && !found && part("Favorites", games.favorites, true)}
        {!problem && !found && part("Recent", games.recent, false)}
        {nothing && <li className="empty">{nothing}</li>}
      </ul>
    </div>
  );
}
