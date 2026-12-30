DELETE FROM daily WHERE (day, day_id) IN (
    SELECT day, day_id FROM daily WHERE day < ?1 ORDER BY day, day_id LIMIT 128
);
