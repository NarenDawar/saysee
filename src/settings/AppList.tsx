import { useState } from "react";
import { TrashIcon } from "../shared/icons";

interface AppListProps {
  id: string;
  label: string;
  placeholder: string;
  names: string[];
  onChange: (names: string[]) => void;
}

export function AppList({ id, label, placeholder, names, onChange }: AppListProps) {
  const [input, setInput] = useState("");

  const add = () => {
    const name = input.trim();
    if (!name) return;
    if (names.some((entry) => entry.toLowerCase() === name.toLowerCase())) {
      setInput("");
      return;
    }
    onChange([...names, name]);
    setInput("");
  };

  const remove = (name: string) => {
    onChange(names.filter((entry) => entry !== name));
  };

  return (
    <>
      <label className="field-label" htmlFor={id}>
        {label}
      </label>
      {names.length > 0 && (
        <ul className="type-list">
          {names.map((name) => (
            <li key={name} className="type-row">
              <span>{name}</span>
              <button
                type="button"
                className="icon-button"
                aria-label={`Remove ${name}`}
                onClick={() => remove(name)}
              >
                <TrashIcon />
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="type-add">
        <input
          id={id}
          className="control"
          type="text"
          placeholder={placeholder}
          value={input}
          onChange={(event) => setInput(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
        />
        <button type="button" className="secondary-button" onClick={add}>
          Add
        </button>
      </div>
    </>
  );
}
