import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';
import type { ChatImageAttachment } from '../../store/types';

export function cn(...inputs: ClassValue[]) {
    return twMerge(clsx(inputs));
}

export interface CatalogModel {
    model_id: string;
    provider: string;
    display_name?: string;
    cost_input_per_mtok: number;
}


export const MAX_CHAT_IMAGE_SIDE = 1568;
export const MAX_CHAT_IMAGES = 4;

export async function resizeImageToAttachment(file: File): Promise<ChatImageAttachment> {
    const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = () => reject(new Error('No se pudo leer la imagen'));
        reader.readAsDataURL(file);
    });

    if (file.type === 'image/gif') {
        const commaIdx = dataUrl.indexOf(',');
        const b64 = commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl;
        return { mime_type: 'image/gif', data_base64: b64, previewUrl: dataUrl };
    }

    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('Imagen inválida'));
        el.src = dataUrl;
    });

    const maxDim = Math.max(img.width, img.height);
    const scale = maxDim > MAX_CHAT_IMAGE_SIDE ? MAX_CHAT_IMAGE_SIDE / maxDim : 1;
    const width = Math.max(1, Math.round(img.width * scale));
    const height = Math.max(1, Math.round(img.height * scale));

    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
        const commaIdx = dataUrl.indexOf(',');
        return {
            mime_type: file.type || 'image/png',
            data_base64: commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl,
            previewUrl: dataUrl,
        };
    }
    ctx.drawImage(img, 0, 0, width, height);
    const outMime = file.type === 'image/png' ? 'image/png' : 'image/jpeg';
    const outDataUrl = canvas.toDataURL(outMime, 0.88);
    const commaIdx = outDataUrl.indexOf(',');
    return {
        mime_type: outMime,
        data_base64: commaIdx >= 0 ? outDataUrl.slice(commaIdx + 1) : outDataUrl,
        previewUrl: outDataUrl,
    };
}

