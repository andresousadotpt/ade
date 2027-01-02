import { serverOf } from "@ade/client";
import { entry, useSession } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";

/** Above the field for messages: nobody has to answer while a schedule works, or it stopped because it needs the user. */
export function ScheduleStrip({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const schedule = session?.schedule;
  if (!schedule || (schedule.over && !schedule.waits)) return null;
  const name = showHidden(schedule.name).text;
  return (
    <section className="helpers" aria-label="Schedule" data-testid="schedule-strip" data-waits={schedule.waits || undefined}>
      <div className="helper-line">
        <Icon name={schedule.waits ? "alert" : "clock"} />
        <span>{schedule.waits ? session.status === "needs_you" ? <><b>{name}</b> needs your answer, and goes on with it</> : <><b>{name}</b> stopped here because it needs you. Write a message to go on</> : <><b>{name}</b> works alone. It stops when it needs you</>}</span>
        {entry.openSchedule && <button type="button" className="secondary" data-testid="see-schedule" onClick={() => entry.openSchedule!(serverOf(sessionId), schedule.id)}>Open schedule</button>}
      </div>
    </section>
  );
}
