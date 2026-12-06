import React from 'react';
import { Loader2 } from 'lucide-react';
import { VideoProgressEvt } from './types';

interface RenderProgressBarProps {
    progressEvt: VideoProgressEvt;
}

export const RenderProgressBar: React.FC<RenderProgressBarProps> = ({ progressEvt }) => (
                <div className="p-3.5 rounded-xl bg-aegis-cyan/10 border border-aegis-cyan/35 space-y-2">
                    <div className="flex items-center justify-between text-xs font-mono text-aegis-cyan">
                        <span className="flex items-center gap-2">
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            {progressEvt.message}
                        </span>
                        <span>{Math.round(progressEvt.progress * 100)}%</span>
                    </div>
                    <div className="w-full h-2 rounded-full bg-black/50 overflow-hidden">
                        <div
                            className="h-full bg-gradient-to-r from-purple-400 to-aegis-cyan transition-all duration-300"
                            style={{ width: `${Math.max(4, Math.round(progressEvt.progress * 100))}%` }}
                        />
                    </div>
                </div>
);
