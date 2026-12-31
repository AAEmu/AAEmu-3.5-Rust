-- Red Dragon (TD 54, 21:30) shipped with start_day_of_week_bit = 0, so its scheduled
-- occurrence never fired. Author it on every weekday (127), matching the other daily
-- world-boss rows in tower_defs.
UPDATE tower_defs
SET start_day_of_week_bit = 127
WHERE id = 54 AND start_day_of_week_bit = 0;
