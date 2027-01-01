import type { Environment, Place } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { placeWords } from "./variables.ts";

/** Who can use a value: this project or all, in this environment or in both. Only places where the session finds it. */
export function PlaceMenu({ testId, project, environment, place, change, disabled }: { testId: string; project: string; environment: Environment; place: Place; change: (place: Place) => void; disabled: boolean }) {
  const places: Place[] = [false, true].flatMap((allProjects) => [environment, null].map((environment) => ({ allProjects, environment })));
  const name = ({ allProjects, environment }: Place) => placeWords(allProjects ? null : project, environment);
  return (
    <Menu testId={testId} className="pill strong" disabled={disabled} button={<><Icon name="project" /><span className="cut">For {name(place)}</span></>}>
      {(close) => (
        <div role="menu" aria-label="Who can use it" className="menu-items">
          {places.map((one) => {
            const on = one.allProjects === place.allProjects && one.environment === place.environment;
            return (
              <button key={name(one)} type="button" role="menuitemradio" aria-checked={on} data-testid={`${testId}-choice`} data-value={name(one)} onClick={() => { change(one); close(); }}>
                <span>{one.allProjects ? "All projects" : showHidden(project).text}<small>{one.environment === null ? "Development and staging" : `Only ${one.environment}`}</small></span>
                {on && <Icon name="check" />}
              </button>
            );
          })}
        </div>
      )}
    </Menu>
  );
}
