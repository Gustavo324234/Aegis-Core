import React from 'react';
import type { FollowupChipItem } from '../../utils/chatCards';

interface FollowupChipsProps {
    chips: FollowupChipItem[];
    onSelectSuggestion: (prompt: string) => void;
}

export const FollowupChips: React.FC<FollowupChipsProps> = ({ chips, onSelectSuggestion }) => {
    const visible = chips.slice(0, 3);
    if (visible.length === 0) return null;

    return (
        <div className="flex flex-wrap items-center gap-1.5 pt-1">
            {visible.map((chip) => (
                <button
                    key={`${chip.label}:${chip.prompt}`}
                    type="button"
                    onClick={() => onSelectSuggestion(chip.prompt)}
                    className="rounded-full border border-aegis-cyan/25 bg-aegis-cyan/[0.06] px-2.5 py-1 text-[11px] text-white/80 hover:border-aegis-cyan/50 hover:bg-aegis-cyan/15 hover:text-aegis-cyan transition-all"
                >
                    {chip.label}
                </button>
            ))}
        </div>
    );
};
